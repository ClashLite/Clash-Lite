//! Protection for persisted WebDAV passwords and remote backup payloads.
//! Windows uses DPAPI (same user/machine as the app); Unix uses an AES-256-GCM key
//! stored in the module's private runtime directory with owner-only permissions.
use crate::features::migration::model::{hex_decode, hex_encode};
use std::path::Path;

pub(crate) const DPAPI_PREFIX: &str = "dpapi:v1:";
#[cfg(unix)]
pub(crate) const AES_PREFIX: &str = "aesgcm:v1:";

#[cfg(windows)]
fn dpapi(bytes: &[u8], protect_direction: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().ok()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI only reads the input during the call and allocates `out` with LocalAlloc.
    unsafe {
        let ok = if protect_direction {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let copy = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(copy)
    }
}

#[cfg(windows)]
pub(crate) fn protect(plain: &[u8], _key_path: &Path) -> Result<String, ()> {
    let bytes = dpapi(plain, true).ok_or(())?;
    Ok(format!("{DPAPI_PREFIX}{}", hex_encode(&bytes)))
}

#[cfg(windows)]
pub(crate) fn unprotect(token: &str, _key_path: &Path) -> Result<Vec<u8>, ()> {
    let data = token.strip_prefix(DPAPI_PREFIX).ok_or(())?;
    let bytes = hex_decode(data).ok_or(())?;
    dpapi(&bytes, false).ok_or(())
}

#[cfg(unix)]
fn load_key(key_path: &Path) -> Result<[u8; 32], ()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    if key_path.exists() {
        let data = std::fs::read(key_path).map_err(|_| ())?;
        return data.try_into().map_err(|_| ());
    }
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|_| ())?;
    if let Some(parent) = key_path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| ())?;
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(key_path)
        .map_err(|_| ())?;
    let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
    f.write_all(&key).map_err(|_| ())?;
    f.sync_all().map_err(|_| ())?;
    Ok(key)
}

#[cfg(unix)]
pub(crate) fn protect(plain: &[u8], key_path: &Path) -> Result<String, ()> {
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    use ring::rand::{SecureRandom, SystemRandom};
    let key = load_key(key_path)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key).map_err(|_| ())?;
    let key = LessSafeKey::new(unbound);
    let mut nonce = [0u8; 12];
    SystemRandom::new().fill(&mut nonce).map_err(|_| ())?;
    let mut data = plain.to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data)
        .map_err(|_| ())?;
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&data);
    Ok(format!("{AES_PREFIX}{}", hex_encode(&out)))
}

#[cfg(unix)]
pub(crate) fn unprotect(token: &str, key_path: &Path) -> Result<Vec<u8>, ()> {
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    let data = token.strip_prefix(AES_PREFIX).ok_or(())?;
    let bytes = hex_decode(data).ok_or(())?;
    if bytes.len() < 12 + 16 {
        return Err(());
    }
    let key = load_key(key_path)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key).map_err(|_| ())?;
    let key = LessSafeKey::new(unbound);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&bytes[..12]);
    let mut body = bytes[12..].to_vec();
    let plain = key
        .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut body)
        .map_err(|_| ())?;
    Ok(plain.to_vec())
}

#[cfg(not(any(windows, unix)))]
pub(crate) fn protect(_plain: &[u8], _key_path: &Path) -> Result<String, ()> {
    Err(())
}
#[cfg(not(any(windows, unix)))]
pub(crate) fn unprotect(_token: &str, _key_path: &Path) -> Result<Vec<u8>, ()> {
    Err(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_tamper() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("webdav.key");
        let token = protect(b"synthetic-secret", &key).unwrap();
        #[cfg(windows)]
        assert!(token.starts_with(DPAPI_PREFIX));
        #[cfg(unix)]
        assert!(token.starts_with(AES_PREFIX));
        assert!(!token.contains("synthetic-secret"));
        assert_eq!(unprotect(&token, &key).unwrap(), b"synthetic-secret");
        let mut tampered = token.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == '0' { '1' } else { '0' });
        assert!(unprotect(&tampered, &key).is_err());
        assert!(unprotect("garbage", &key).is_err());
    }
}
