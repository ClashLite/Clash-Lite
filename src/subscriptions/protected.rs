//! Encrypt only persisted profile URLs. Keep IPC, card summaries and import formats independent.
use super::Source;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const PREFIX: &str = "dpapi:v1:";

pub(crate) fn dpapi_transform(bytes: &[u8], protect: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().ok()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI reads the input during the call and allocates the output with LocalAlloc.
    unsafe {
        let ok = if protect {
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

pub(super) fn serialize<S: Serializer>(source: &Source, s: S) -> Result<S::Ok, S::Error> {
    if let Source::Remote(url) = source
        && !url.starts_with("dpapi:")
    {
        let bytes = dpapi_transform(url.as_bytes(), true).ok_or_else(|| {
            serde::ser::Error::custom(crate::i18n::t().subscription.encrypt_failed)
        })?;
        let mut value = PREFIX.to_string();
        use std::fmt::Write;
        for b in bytes {
            write!(value, "{b:02x}").unwrap();
        }
        return Source::Remote(value).serialize(s);
    }
    source.serialize(s)
}

fn unlock(value: &str) -> Option<String> {
    let data = value.strip_prefix(PREFIX)?;
    if data.len() > 131072 || !data.is_ascii() || !data.len().is_multiple_of(2) {
        return None;
    }
    let bytes = (0..data.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&data[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    String::from_utf8(dpapi_transform(&bytes, false)?).ok()
}
pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Source, D::Error> {
    let mut source = Source::deserialize(d)?;
    // Never discard the catalog or overwrite another user's unreadable ciphertext.
    if let Source::Remote(url) = &mut source
        && let Some(raw) = unlock(url)
    {
        *url = raw;
    }
    Ok(source)
}
#[test]
fn roundtrip_and_preserve_unreadable() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Stored(#[serde(with = "super::protected")] Source);
    let raw = "https://example.org/feed?token=sample";
    let original = Stored(Source::Remote(raw.into()));
    let json = serde_json::to_string(&original).unwrap();
    assert!(!json.contains("sample") && json.contains(PREFIX));
    assert!(serde_json::from_str::<Stored>(&json).unwrap().0 == original.0);
    for url in [raw, "dpapi:v1:abc", "dpapi:v1:0011"] {
        let encoded = serde_json::to_string(&Source::Remote(url.into())).unwrap();
        let stored: Stored = serde_json::from_str(&encoded).unwrap();
        assert!(stored.0 == Source::Remote(url.into()));
        if url != raw {
            assert_eq!(serde_json::to_string(&stored).unwrap(), encoded);
        }
    }
}
