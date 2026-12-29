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

impl Payload {
    /// Apply the same validation to the picker, clipboard and Android shares.
    pub fn into_operation(self) -> Result<crate::subscriptions::Operation, &'static str> {
        use crate::subscriptions::{Operation, Source};
        match self {
            Self::Remote(url) => Ok(Operation::Import(Source::Remote(url).validate()?)),
            Self::Links(text) => Ok(Operation::Paste(text)),
        }
    }
}

fn encode(data: &str) -> Result<QrCode, &'static str> {
    let trimmed = data.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_QR_PAYLOAD {
        return Err(t().files.qr_encode_failed);
    }
    QrCode::new(trimmed.as_bytes()).map_err(|_| t().files.qr_encode_failed)
}

/// An ephemeral grid for the Android canvas. The renderer adds the quiet zone.
/// Keep the exact payload and QR version used by the desktop encoder.
pub fn encode_grid(data: &str) -> Result<Vec<String>, &'static str> {
    let code = encode(data)?;
    Ok((0..code.width())
        .map(|y| {
            (0..code.width())
                .map(|x| {
                    if code[(x, y)] == Color::Dark {
                        '#'
                    } else {
                        '.'
                    }
                })
                .collect()
        })
        .collect())
}

/// Encodes `data` into a self-contained square SVG string with a quiet zone.
/// Render via `canvas(nsh_core::svg::drawing(&svg))` so credential QR codes are never cached.
pub fn encode_svg(data: &str) -> Result<String, &'static str> {
    let code = encode(data)?;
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
    let image = decoder.decode().map_err(|_| invalid)?;
    if image.color().has_alpha() {
        // PNGs copied from a browser can have transparent black quiet zones.
        let rgba = image.into_rgba8();
        return decode_rgba(width as usize, height as usize, rgba.as_raw());
    }
    let img = image.into_luma8();
    let (w, h) = img.dimensions();
    decode_luma(w as usize, h as usize, img.as_raw())
}

/// Decode a tightly packed luminance plane without staging a photo or encoding a PNG.
#[optimize(speed)]
pub fn decode_luma(w: usize, h: usize, pixels: &[u8]) -> Result<Payload, &'static str> {
    if w == 0
        || h == 0
        || w.max(h) > 8192
        || pixels.len() > 16_000_000
        || w.checked_mul(h) != Some(pixels.len())
    {
        return Err(t().files.qr_invalid_image);
    }
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| pixels[y * w + x]);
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
#[cfg(all(feature = "ui", not(target_os = "android")))]
pub fn decode_clipboard() -> Result<Payload, &'static str> {
    let mut clipboard = arboard::Clipboard::new().map_err(|_| t().files.qr_clipboard_empty)?;
    let image = clipboard
        .get_image()
        .map_err(|_| t().files.qr_clipboard_empty)?;
    decode_rgba(image.width, image.height, image.bytes.as_ref())
}

#[cfg(target_os = "android")]
pub fn decode_clipboard() -> Result<Payload, &'static str> {
    decode_clipboard_file(crate::platform::android::clipboard_image().as_deref())
}

#[cfg(any(target_os = "android", test))]
fn decode_clipboard_file(path: Option<&Path>) -> Result<Payload, &'static str> {
    decode_staged(path.ok_or(t().files.qr_clipboard_empty)?)
}

pub fn decode_staged(path: &Path) -> Result<Payload, &'static str> {
    let result = decode_file(path);
    if path.parent().is_some_and(|d| d.ends_with("cache/picked")) {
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
    fn camera_luma_accepts_rotated_qr_and_rejects_invalid_frames() {
        let url = "https://example.invalid/camera";
        let mut gray = image::load_from_memory(&synthetic_qr_png(url))
            .unwrap()
            .into_luma8();
        for _ in 0..4 {
            let side = gray.width() as usize;
            assert_eq!(
                decode_luma(side, side, gray.as_raw()),
                Ok(Payload::Remote(url.into()))
            );
            gray = image::imageops::rotate90(&gray);
        }
        assert!(decode_luma(0, 0, &[]).is_err());
        assert!(decode_luma(192, 192, &[0; 191]).is_err());
        assert!(decode_luma(usize::MAX, 2, &[0, 0]).is_err());
        assert!(decode_luma(256, 256, &vec![255; 256 * 256]).is_err());
    }

    #[test]
    fn android_share_grid_encodes_only_the_synthetic_subscription() {
        let value = "http://127.0.0.1:19280/select-a.yaml";
        let grid = include_str!("../android/tests/select-a.qr");
        assert_eq!(
            encode_grid(value).unwrap(),
            grid.lines().collect::<Vec<_>>()
        );
        assert!(encode_grid(" ").is_err());
        assert!(encode_grid(&"x".repeat(MAX_QR_PAYLOAD + 1)).is_err());
        let code = QrCode::new(value.as_bytes()).unwrap();
        assert_eq!(grid.lines().count(), code.width());
        for (y, row) in grid.lines().enumerate() {
            assert_eq!(row.len(), code.width());
            for (x, pixel) in row.chars().enumerate() {
                assert_eq!(
                    pixel,
                    if code[(x, y)] == Color::Dark {
                        '#'
                    } else {
                        '.'
                    }
                );
            }
        }
        assert_eq!(
            decode_bytes(&synthetic_qr_png(value)),
            Ok(Payload::Remote(value.into()))
        );
    }

    #[test]
    fn transparent_png_matches_clipboard_and_common_picture_formats() {
        use image::{DynamicImage, ImageFormat};
        let url = "https://example.invalid/sub";
        let expected = Ok(Payload::Remote(url.to_owned()));
        let qr = image::load_from_memory(&synthetic_qr_png(url)).unwrap();
        let mut alpha = qr.to_rgba8();
        for pixel in alpha.pixels_mut() {
            *pixel = image::Rgba([0, 0, 0, 255 - pixel[0]]);
        }
        assert_eq!(
            decode_rgba(
                alpha.width() as usize,
                alpha.height() as usize,
                alpha.as_raw()
            ),
            expected
        );
        for (image, format) in [
            (DynamicImage::ImageRgba8(alpha), ImageFormat::Png),
            (qr.clone(), ImageFormat::Jpeg),
            (qr.clone(), ImageFormat::Bmp),
            (DynamicImage::ImageRgba8(qr.to_rgba8()), ImageFormat::Ico),
        ] {
            let mut out = std::io::Cursor::new(Vec::new());
            image.write_to(&mut out, format).unwrap();
            assert_eq!(decode_bytes(out.get_ref()), expected, "{format:?}");
        }
    }

    #[test]
    fn clipboard_and_share_validate_before_import_and_preserve_originals() {
        use crate::subscriptions::{Operation, Source, shared_operation};
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("source.png");
        let path = root.path().join("cache/picked/copy.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        assert_eq!(
            decode_clipboard_file(None),
            Err(t().files.qr_clipboard_empty)
        );
        image::GrayImage::new(80, 80).save(&path).unwrap();
        assert_eq!(
            decode_clipboard_file(Some(&path)),
            Err(t().files.qr_not_found)
        );
        assert!(!path.exists());
        let url = "https://example.invalid/feed";
        std::fs::write(&original, synthetic_qr_png(url)).unwrap();
        for shared in [false, true] {
            std::fs::copy(&original, &path).unwrap();
            let op = if shared {
                shared_operation(&format!("image:{}", path.display()), root.path())
            } else {
                decode_clipboard_file(Some(&path)).and_then(Payload::into_operation)
            };
            assert!(matches!(op, Ok(Operation::Import(Source::Remote(link))) if link == url));
            assert!(!path.exists());
        }
        assert!(decode_staged(&original).is_ok());
        assert!(original.exists());
        assert!(
            decode_bytes(&synthetic_qr_png("https://user:pw@example.invalid/sub"))
                .and_then(Payload::into_operation)
                .is_err()
        );
    }

    #[test]
    #[ignore = "requires CLASHLITE_TEST_EXE pointing to a trusted local Concord"]
    fn staged_qr_import_creates_a_durable_subscription() {
        use crate::subscriptions::Catalog;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("cache/picked/node.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            synthetic_qr_png("trojan://demo@127.0.0.1:1234#Synthetic"),
        )
        .unwrap();
        let op = decode_staged(&path).unwrap().into_operation().unwrap();
        assert!(!path.exists());
        let exe = std::env::var_os("CLASHLITE_TEST_EXE").unwrap();
        let catalog = Catalog::default()
            .apply(op, root.path(), Path::new(&exe))
            .unwrap();
        let restored: Catalog =
            serde_json::from_slice(&serde_json::to_vec(&catalog).unwrap()).unwrap();
        let cards = restored.cards();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].local.as_ref().unwrap().exists());
    }

    #[test]
    fn staged_image_is_consumed_even_after_decode_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache/picked/qr.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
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
        #[cfg(feature = "ui")]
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
