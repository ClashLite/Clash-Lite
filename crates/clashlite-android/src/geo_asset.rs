//! Optional build-time Geo compression. Only packaged assets use this format.
//! The caller still verifies the decoded file against the original Geo lock.
use std::io::{self, Read, Write};

const LIMIT: u64 = 64 * 1024 * 1024;

fn unpack(mut input: impl Read, mut output: impl Write, limit: u64) -> io::Result<()> {
    let mut header = [0_u8; 8];
    input.read_exact(&mut header)?;
    if &header[..4] != b"CLB1" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let expected = u64::from(u32::from_be_bytes(header[4..].try_into().unwrap()));
    if expected == 0 || expected > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut reader = brotli_decompressor::Decompressor::new(input, 65_536).take(expected + 1);
    if io::copy(&mut reader, &mut output)? != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.flush()
}

#[cfg(target_os = "android")]
pub(super) fn expand_temp(path: &std::path::Path) -> io::Result<()> {
    let mut output =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    unpack(std::fs::File::open(path)?, output.as_file_mut(), LIMIT)?;
    output.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_geo_checks_size_and_truncation() {
        let mut frame = b"CLB1\0\0\0\x11\x0b\x08\x80local Geo fixture\x03".to_vec();
        let mut out = Vec::new();
        unpack(frame.as_slice(), &mut out, LIMIT).unwrap();
        assert_eq!(out, b"local Geo fixture");
        assert!(unpack(frame.as_slice(), io::sink(), 16).is_err());
        assert!(unpack(&frame[..frame.len() - 4], io::sink(), LIMIT).is_err());
        for length in [0, 16, 18] {
            frame[7] = length;
            assert!(unpack(frame.as_slice(), io::sink(), LIMIT).is_err());
        }
        assert!(unpack(&b"original"[..], io::sink(), LIMIT).is_err());
    }

    #[test]
    #[ignore = "requires the local compact geodata test directory"]
    fn real_assets_match_originals() {
        let dir = std::path::PathBuf::from(std::env::var_os("CLASHLITE_TEST_GEO_DIR").unwrap());
        for name in ["GeoSite.dat", "Country.mmdb"] {
            let mut out = Vec::new();
            unpack(
                std::fs::File::open(dir.join(name)).unwrap(),
                &mut out,
                LIMIT,
            )
            .unwrap();
            let original = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/geo")
                .join(name);
            assert!(out == std::fs::read(original).unwrap());
        }
    }
}
