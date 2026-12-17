use super::*;
use windows::{
    Win32::{
        Graphics::Imaging::*,
        Storage::FileSystem::GetDriveTypeW,
        System::Com::*,
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    },
    core::HSTRING,
};

pub(super) fn load(path: &str) -> Option<Arc<RenderImage>> {
    let bytes = path.as_bytes();
    if !bytes.first()?.is_ascii_alphabetic()
        || bytes.get(1..3) != Some(b":\\")
        || !path.get(3..)?.to_ascii_lowercase().ends_with(".exe")
        || path[3..].contains([':', '\0'])
    {
        return None;
    }
    // Read icon resources only from local drives. Never resolve UNC paths or launch an EXE.
    unsafe {
        if GetDriveTypeW(&HSTRING::from(&path[..3])) != 3 {
            return None;
        }
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let image = bitmap(path);
        CoUninitialize();
        image
    }
}
fn bitmap(path: &str) -> Option<Arc<RenderImage>> {
    // WIC copies the icon. Release the HICON immediately, including on conversion failure.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut icon = HICON::default();
        if ExtractIconExW(&HSTRING::from(path), 0, Some(&mut icon), None, 1) != 1
            || icon.is_invalid()
        {
            return None;
        }
        let bitmap = factory.CreateBitmapFromHICON(icon);
        let _ = DestroyIcon(icon);
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &bitmap.ok()?).ok()?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height).ok()?;
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return None;
        }
        let mut pixels = image::RgbaImage::new(width, height);
        source
            .CopyPixels(std::ptr::null(), width * 4, pixels.as_mut())
            .ok()?;
        Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
    }
}
#[test]
fn reads_local_exe_only() {
    assert!(load(r"\\server\folder\sample.exe").is_none());
    let path =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
    assert!(load(path.to_str().unwrap()).is_some());
}
