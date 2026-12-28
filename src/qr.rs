//! Offline QR code generation (SVG for direct canvas rendering, never cached) and
//! decoding from user-selected image files for subscription URLs and share links.
use crate::i18n::t;
use qrcode::{Color, QrCode};
use std::io::Read;
use std::path::Path;

const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_QR_PAYLOAD: usize = 2953;

/// Supported payloads extracted from a QR image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    Remote(String),
    Links(String),
}

/// Encodes `data` into a self-contained square SVG string with a quiet zone.
/// Render via `canvas(nsh_core::svg::drawing(&svg))` so credential QR codes are never cached.
pub fn encode_svg(data: &str) -> Result<String, &'static str> {
    let trimmed = data.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_QR_PAYLOAD {
        return Err(t().files.qr_encode_failed);
    }
    let code = QrCode::new(trimmed.as_bytes()).map_err(|_| t().files.qr_encode_failed)?;
    let width = code.width();
    let quiet = 2usize;
    let total = width + quiet * 2;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total} {total}" shape-rendering="crispEdges"><rect width="{total}" height="{total}" fill="#ffffff"/><path fill="#000000" d=""##
    );
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == Color::Dark {
                svg.push_str(&format!("M{} {}h1v1h-1z", x + quiet, y + quiet));
            }
        }
    }
    svg.push_str(r##""/></svg>"##);
    Ok(svg)
}

/// Decodes a QR code from raw PNG/JPEG/BMP/ICO bytes and classifies it into a subscription import payload.
#[optimize(speed)]
pub fn decode_bytes(bytes: &[u8]) -> Result<Payload, &'static str> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(t().files.qr_invalid_image);
    }
    // The compressed size alone does not bound a shared image's decoded buffers.
    let invalid = t().files.qr_invalid_image;
    let reader = || {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| invalid)
    };
    let (width, height) = reader()?.into_dimensions().map_err(|_| invalid)?;
    if u64::from(width) * u64::from(height) > 16_000_000 || width.max(height) > 8192 {
        return Err(invalid);
    }
    let mut decoder = reader()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 * 1024 * 1024);
    decoder.limits(limits);
    let img = decoder.decode().map_err(|_| invalid)?.into_luma8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err(t().files.qr_invalid_image);
    }
    let mut prepared =
        rqrr::PreparedImage::prepare_from_greyscale(w as usize, h as usize, |x, y| {
            img.get_pixel(x as u32, y as u32).0[0]
        });
    let grids = prepared.detect_grids();
    for grid in grids {
        if let Ok((_, content)) = grid.decode() {
            return classify(&content);
        }
    }
    Err(t().files.qr_not_found)
}

/// Decodes a QR code from raw RGBA8 pixels (e.g. clipboard image) and classifies it.
#[optimize(speed)]
pub fn decode_rgba(width: usize, height: usize, rgba: &[u8]) -> Result<Payload, &'static str> {
    if width == 0 || height == 0 {
        return Err(t().files.qr_clipboard_empty);
    }
    let expected = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .ok_or(t().files.qr_invalid_image)?;
    if rgba.len() < expected || expected as u64 > MAX_IMAGE_BYTES * 4 {
        return Err(t().files.qr_invalid_image);
    }
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        let i = (y * width + x) * 4;
        let r = rgba[i] as u32;
        let g = rgba[i + 1] as u32;
        let b = rgba[i + 2] as u32;
        let a = rgba[i + 3] as u32;
        // Composite transparent pixels over white so dark-on-transparent QR codes stay readable.
        let luma = (299 * r + 587 * g + 114 * b) / 1000;
        ((luma * a + 255 * (255 - a)) / 255) as u8
    });
    for grid in prepared.detect_grids() {
        if let Ok((_, content)) = grid.decode() {
            return classify(&content);
        }
    }
    Err(t().files.qr_not_found)
}

/// Reads an image from the system clipboard on explicit user action and extracts a payload.
#[cfg(not(target_os = "android"))]
pub fn decode_clipboard() -> Result<Payload, &'static str> {
    let mut clipboard = arboard::Clipboard::new().map_err(|_| t().files.qr_clipboard_empty)?;
    let image = clipboard
        .get_image()
        .map_err(|_| t().files.qr_clipboard_empty)?;
    decode_rgba(image.width, image.height, image.bytes.as_ref())
}

#[cfg(target_os = "android")]
pub fn decode_clipboard() -> Result<Payload, &'static str> {
    let path = crate::platform::android::clipboard_image().ok_or(t().files.qr_clipboard_empty)?;
    decode_staged(&path)
}

#[cfg(any(target_os = "android", test))]
pub fn decode_staged(path: &Path) -> Result<Payload, &'static str> {
    let result = decode_file(path);
    if cfg!(test) || path.parent().is_some_and(|d| d.ends_with("cache/picked")) {
        let _ = std::fs::remove_file(path);
    }
    result
}

/// Reads an image file (bounded to 16 MiB) and extracts a subscription URL or share link.
pub fn decode_file(path: &Path) -> Result<Payload, &'static str> {
    let mut buf = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut buf))
        .map_err(|_| t().files.qr_invalid_image)?;
    if buf.len() as u64 > MAX_IMAGE_BYTES {
        return Err(t().files.qr_invalid_image);
    }
    decode_bytes(&buf)
}

pub(crate) fn classify(raw: &str) -> Result<Payload, &'static str> {
    let text = raw.trim();
    if text.is_empty() {
        return Err(t().files.qr_unsupported);
    }
    let is_http = ["http://", "https://"].iter().any(|prefix| {
        text.get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
    });
    if is_http {
        let u = url::Url::parse(text).map_err(|_| t().files.qr_unsupported)?;
        if matches!(u.scheme(), "http" | "https") && u.has_host() {
            return Ok(Payload::Remote(text.to_owned()));
        }
        return Err(t().files.qr_unsupported);
    }
    if crate::subscriptions::links::convert(text).is_some() {
        return Ok(Payload::Links(text.to_owned()));
    }
    Err(t().files.qr_unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_qr_png(content: &str) -> Vec<u8> {
        let code = QrCode::new(content.as_bytes()).unwrap();
        let w = code.width();
        let scale = 6u32;
        let quiet = 4u32;
        let dim = (w as u32 + quiet * 2) * scale;
        let mut img = image::GrayImage::from_pixel(dim, dim, image::Luma([255u8]));
        for y in 0..w {
            for x in 0..w {
                if code[(x, y)] == Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(
                                (x as u32 + quiet) * scale + dx,
                                (y as u32 + quiet) * scale + dy,
                                image::Luma([0u8]),
                            );
                        }
                    }
                }
            }
        }
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageLuma8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn staged_image_is_consumed_even_after_decode_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("qr.png");
        let url = "https://example.invalid/profile";
        std::fs::write(&path, synthetic_qr_png(url)).unwrap();
        assert_eq!(decode_staged(&path), Ok(Payload::Remote(url.into())));
        assert!(!path.exists());
        std::fs::write(&path, b"not an image").unwrap();
        assert_eq!(decode_staged(&path), Err(t().files.qr_invalid_image));
        assert!(!path.exists());
    }

    #[test]
    fn qr_roundtrip_decodes_subscription_and_share_link_and_rejects_invalid() {
        let url = "https://sub.example.test/api/v1/client?token=demo123";
        let svg = encode_svg(url).unwrap();
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
        assert!(nsh_core::svg::drawing(&svg).is_ok());

        let png = synthetic_qr_png(url);
        assert_eq!(decode_bytes(&png), Ok(Payload::Remote(url.to_owned())));

        let ss = "ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ=@198.51.100.1:8388#DemoNode";
        let ss_png = synthetic_qr_png(ss);
        assert_eq!(decode_bytes(&ss_png), Ok(Payload::Links(ss.to_owned())));

        let bad_payload = synthetic_qr_png("hello plain text without link");
        assert_eq!(decode_bytes(&bad_payload), Err(t().files.qr_unsupported));

        assert_eq!(
            decode_bytes(b"not-an-image"),
            Err(t().files.qr_invalid_image)
        );
        assert!(encode_svg("").is_err());

        // RGBA clipboard path roundtrip (including alpha compositing).
        let decoded_img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(
            decode_rgba(
                decoded_img.width() as usize,
                decoded_img.height() as usize,
                decoded_img.as_raw(),
            ),
            Ok(Payload::Remote(url.to_owned()))
        );
        assert_eq!(decode_rgba(0, 0, &[]), Err(t().files.qr_clipboard_empty));
    }
}
