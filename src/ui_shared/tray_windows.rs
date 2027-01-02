//! Standalone Win32 native tray used identically by the NSH and CPUI
//! frontends on Windows. A dedicated thread owns a hidden top-level window
//! (a message-only window would not receive the `TaskbarCreated` broadcast)
//! and runs its message loop; the UI thread only swaps the latest
//! [`TraySpec`] into shared state and posts `WM_APP + 2`.
//!
//! Every Win32 import and signature follows `windows = "0.101"` as used by
//! upstream `nsh-platform-windows/src/tray.rs` (same crate major line) and
//! cross-checked against the 0.101 sources: `GetMessageW(*mut MSG, …)`,
//! `TrackPopupMenuEx` returning a `BOOL` whose value is the command id under
//! `TPM_RETURNCMD`, `RegisterClassW` returning `u16`, and so on.

use super::{TrayActionId, TrayEvent, TrayItemSpec, TraySpec};
use std::sync::{Arc, Mutex, Once};
use std::task::Waker;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, HGDIOBJ,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Shell::{
            NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CREATESTRUCTW, CW_USEDEFAULT, ChangeWindowMessageFilterEx,
            CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
            DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW,
            GetWindowLongPtrW, HICON, HMENU, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
            MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW, PostMessageW, PostQuitMessage,
            RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow,
            SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
            TranslateMessage, WM_APP, WM_CONTEXTMENU, WM_DESTROY, WM_NCCREATE, WM_NULL, WNDCLASSW,
            WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
};
use windows::core::{PCWSTR, w};

/// The message the notification area sends our window (`NOTIFYICON_VERSION_4`).
const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
/// Apply the latest shared [`TraySpec`] to the icon/menu.
const WM_APPLY: u32 = WM_APP + 2;
/// Tear the window (and thread) down.
const WM_STOP: u32 = WM_APP + 3;
const UID: u32 = 1;
/// `NIN_KEYSELECT`: Enter/Space on the focused icon (`NIN_SELECT | NINF_KEY`).
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// Longest tooltip in UTF-16 units including the NUL (`szTip` is 128).
const MAX_TIP: usize = 128;
const CLASS: PCWSTR = w!("ClashLiteNativeTray");

struct Shared {
    spec: Mutex<Option<TraySpec>>,
    events: Mutex<Vec<TrayEvent>>,
    waker: Mutex<Option<Waker>>,
    hwnd: Mutex<isize>,
}

impl Shared {
    fn push(&self, event: TrayEvent) {
        self.events.lock().expect("tray events").push(event);
        if let Some(waker) = self.waker.lock().expect("tray waker").as_ref() {
            waker.wake_by_ref();
        }
    }
    fn post(&self, msg: u32) {
        let raw = *self.hwnd.lock().expect("tray hwnd");
        if raw != 0 {
            // SAFETY: `raw` is our window, alive until the thread joins in `Drop`.
            let _ = unsafe { PostMessageW(Some(HWND(raw as *mut _)), msg, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// Window state, owned by the tray thread behind `GWLP_USERDATA`.
struct WinState {
    shared: Arc<Shared>,
    taskbar_created: u32,
    icon: HICON,
    added: bool,
}

pub(super) struct Inner {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    last_hash: u64,
}

impl Inner {
    pub(super) fn new() -> Result<Self, String> {
        let shared = Arc::new(Shared {
            spec: Mutex::new(None),
            events: Mutex::new(Vec::new()),
            waker: Mutex::new(None),
            hwnd: Mutex::new(0),
        });
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<isize, String>>();
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("clashlite-tray".into())
            .spawn(move || run(thread_shared, ready_tx))
            .map_err(|e| format!("tray thread: {e}"))?;
        match ready_rx.recv() {
            Ok(Ok(hwnd)) => {
                *shared.hwnd.lock().expect("tray hwnd") = hwnd;
                Ok(Self {
                    shared,
                    thread: Some(thread),
                    last_hash: 0,
                })
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(e) => {
                let _ = thread.join();
                Err(format!("tray thread died: {e}"))
            }
        }
    }

    pub(super) fn sync(&mut self, spec: &TraySpec) {
        if spec.hash == self.last_hash {
            return;
        }
        self.last_hash = spec.hash;
        *self.shared.spec.lock().expect("tray spec") = Some(spec.clone());
        self.shared.post(WM_APPLY);
    }

    pub(super) fn poll_events(&mut self) -> Vec<TrayEvent> {
        std::mem::take(&mut *self.shared.events.lock().expect("tray events"))
    }

    pub(super) fn set_waker(&mut self, waker: Waker) {
        *self.shared.waker.lock().expect("tray waker") = Some(waker);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shared.post(WM_STOP);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: Arc<Shared>, ready: std::sync::mpsc::Sender<Result<isize, String>>) {
    match create(Arc::clone(&shared)) {
        Ok(hwnd) => {
            let _ = ready.send(Ok(hwnd.0 as isize));
            let mut message = MSG::default();
            // SAFETY: `message` is a live `MSG`; `GetMessageW` returns 0 on
            // `WM_QUIT` and -1 on failure (windows 0.101: `*mut MSG`).
            while unsafe { GetMessageW(std::ptr::addr_of_mut!(message), None, 0, 0) }.0 > 0 {
                // SAFETY: `message` was filled by `GetMessageW`.
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        Err(e) => {
            let _ = ready.send(Err(e));
        }
    }
}

fn create(shared: Arc<Shared>) -> Result<HWND, String> {
    static CLASS_MADE: Once = Once::new();
    // SAFETY: a null name asks for the module of this process.
    let instance =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    CLASS_MADE.call_once(|| {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: windows::Win32::Foundation::HINSTANCE(instance.0),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // SAFETY: `class` is a live `WNDCLASSW` whose name lives for the program.
        unsafe {
            RegisterClassW(&class);
        }
    });
    let state = Box::new(WinState {
        shared,
        // SAFETY: a valid string.
        taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        icon: HICON::default(),
        added: false,
    });
    let pointer = Box::into_raw(state);
    // Top-level hidden `WS_POPUP` window (not `HWND_MESSAGE`): only a plain
    // window receives the `TaskbarCreated` broadcast when Explorer restarts.
    // SAFETY: the class is ours; the pointer reaches `procedure` as the
    // creation parameter and is freed in `WM_DESTROY`.
    let handle = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!(""),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
            Some(pointer.cast()),
        )
    };
    let hwnd = match handle {
        Ok(hwnd) => hwnd,
        Err(e) => {
            // SAFETY: the window was not made, so nothing else has the pointer.
            drop(unsafe { Box::from_raw(pointer) });
            return Err(format!("CreateWindowExW: {e}"));
        }
    };
    // A process that runs elevated is told of the taskbar only if it lets
    // that message through.
    // SAFETY: the window is ours and `pointer` remains valid until `WM_NCDESTROY`.
    unsafe {
        let _ = ChangeWindowMessageFilterEx(hwnd, (*pointer).taskbar_created, MSGFLT_ALLOW, None);
    }
    // SAFETY: the window is ours and its data is the box made above.
    let state = unsafe { &mut *pointer };
    apply_spec(hwnd, state);
    Ok(hwnd)
}

fn spec_of(state: &WinState) -> Option<TraySpec> {
    state.shared.spec.lock().expect("tray spec").clone()
}

fn notify_data(hwnd: HWND, state: &WinState) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: state.icon,
        ..Default::default()
    };
    let tip = spec_of(state)
        .map(|s| s.tooltip)
        .unwrap_or_else(|| "Clash Lite".into());
    for (to, unit) in data.szTip.iter_mut().zip(tip_units(&tip)) {
        *to = unit;
    }
    data
}

/// Adds the icon, or brings it up to date (mirrors vendor `place`).
fn show(hwnd: HWND, state: &mut WinState) {
    let data = notify_data(hwnd, state);
    let notify = |msg, d: &NOTIFYICONDATAW| {
        // SAFETY: `data` is a complete structure of its own size.
        unsafe { Shell_NotifyIconW(msg, d) }.as_bool()
    };
    if state.added && notify(NIM_MODIFY, &data) {
        return;
    }
    if notify(NIM_ADD, &data) {
        let mut versioned = data;
        versioned.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = notify(NIM_SETVERSION, &versioned);
        state.added = true;
        return;
    }
    state.added = notify(NIM_MODIFY, &data);
}

/// Rebuilds `HICON` from the shared spec and refreshes the shell icon.
fn apply_spec(hwnd: HWND, state: &mut WinState) {
    let Some(spec) = spec_of(state) else { return };
    let (w, h, rgba) = spec.icon.rgba();
    let icon = make_icon(hwnd, *w, *h, rgba);
    if !icon.is_invalid() {
        if !state.icon.is_invalid() {
            // SAFETY: an icon this module made and no longer uses.
            let _ = unsafe { DestroyIcon(state.icon) };
        }
        state.icon = icon;
    }
    show(hwnd, state);
}

extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: the creation parameter of this window is the pointer `create` passed.
        unsafe {
            let create = lparam.0 as *const CREATESTRUCTW;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*create).lpCreateParams as isize);
        }
    }
    // SAFETY: user data is the box `create` made, or 0 before the first
    // message, which a null pointer stands for; freed in `WM_DESTROY`.
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WinState).as_mut() };
    let Some(state) = state else {
        // SAFETY: the default handling of a message of this window.
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    match message {
        WM_APPLY => apply_spec(hwnd, state),
        WM_STOP => {
            // SAFETY: our window; `WM_DESTROY` removes the icon and frees state.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        WM_TRAY_CALLBACK => notified(hwnd, state, wparam, lparam),
        WM_DESTROY => {
            let data = notify_data(hwnd, state);
            // SAFETY: nothing uses the handles after this.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                if !state.icon.is_invalid() {
                    let _ = DestroyIcon(state.icon);
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(std::ptr::from_mut(state)));
                PostQuitMessage(0);
            }
        }
        _ if message == state.taskbar_created => {
            // Explorer restarted and forgot every icon: add ours again.
            state.added = false;
            apply_spec(hwnd, state);
        }
        _ => {
            // SAFETY: the default handling of a message of this window.
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
    }
    windows::Win32::Foundation::LRESULT(0)
}

fn notified(hwnd: HWND, state: &mut WinState, wparam: WPARAM, lparam: LPARAM) {
    let event = (lparam.0 & 0xffff) as u32;
    if event == NIN_SELECT || event == NIN_KEYSELECT {
        state.shared.push(TrayEvent::PrimaryClick);
    } else if event == WM_CONTEXTMENU {
        let x = i32::from((wparam.0 & 0xffff) as u16 as i16);
        let y = i32::from(((wparam.0 >> 16) & 0xffff) as u16 as i16);
        popup(hwnd, state, x, y);
    }
}

fn popup(hwnd: HWND, state: &WinState, x: i32, y: i32) {
    let Some(spec) = spec_of(state) else { return };
    let Some((menu, ids)) = build_popup(&spec.items) else {
        return;
    };
    // SAFETY: the menu is this window's; foreground so it closes on an
    // outside click, and a follow-up `WM_NULL` so the next open works.
    let picked = unsafe {
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenuEx(
            menu,
            (TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
            x,
            y,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        picked
    };
    // With `TPM_RETURNCMD` the `BOOL` return carries the command id.
    if let Ok(n) = usize::try_from(picked.0)
        && n >= 1
        && let Some(id) = ids.get(n - 1)
    {
        state.shared.push(TrayEvent::Action(id.clone()));
    }
    // SAFETY: the popup is closed and its submenus go with it.
    let _ = unsafe { DestroyMenu(menu) };
}

/// Builds a Win32 popup recursively; command ids are sequential from 1 and
/// kept in `ids` in the same order.
fn build_popup(items: &[TrayItemSpec]) -> Option<(HMENU, Vec<TrayActionId>)> {
    if items.is_empty() {
        return None;
    }
    // SAFETY: makes a menu this call owns; destroyed by the caller.
    let handle = unsafe { CreatePopupMenu() }.ok()?;
    let mut ids = Vec::new();
    fill(handle, items, &mut ids);
    Some((handle, ids))
}

fn fill(handle: HMENU, items: &[TrayItemSpec], ids: &mut Vec<TrayActionId>) {
    for item in items {
        // SAFETY: `handle` is a menu made here; text is null-terminated and copied.
        unsafe {
            match item {
                TrayItemSpec::Separator => {
                    let _ = AppendMenuW(handle, MF_SEPARATOR, 0, PCWSTR::null());
                }
                TrayItemSpec::Action {
                    id,
                    label,
                    checked,
                    disabled,
                } => {
                    ids.push(id.clone());
                    let mut flags = MF_STRING;
                    if *disabled {
                        flags |= MF_GRAYED;
                    }
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    let text = wide(label);
                    let _ = AppendMenuW(handle, flags, ids.len(), PCWSTR(text.as_ptr()));
                }
                TrayItemSpec::Submenu { label, items } => {
                    if let Ok(sub) = CreatePopupMenu() {
                        fill(sub, items, ids);
                        let text = wide(label);
                        let _ = AppendMenuW(
                            handle,
                            MF_POPUP | MF_STRING,
                            sub.0 as usize,
                            PCWSTR(text.as_ptr()),
                        );
                    }
                }
            }
        }
    }
}

/// `text` as null-terminated UTF-16; `&` would mark an accelerator, so doubled.
fn wide(text: &str) -> Vec<u16> {
    text.replace('&', "&&")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// Tooltip cut to fit `szTip` (127 units + NUL), whole characters only.
fn tip_units(tip: &str) -> Vec<u16> {
    let mut units = Vec::new();
    let mut buffer = [0u16; 2];
    for c in tip.chars() {
        let encoded = c.encode_utf16(&mut buffer);
        if units.len() + encoded.len() > MAX_TIP - 1 {
            break;
        }
        units.extend_from_slice(encoded);
    }
    units
}

/// Nearest-neighbour scale of straight RGBA to a `side`×`side` BGRA `HICON`
/// at the window's DPI (`SM_CXSMICON`), per vendor `make_icon`.
fn make_icon(hwnd: HWND, src_w: u32, src_h: u32, rgba: &[u8]) -> HICON {
    // SAFETY: plain queries.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { 96 } else { dpi };
    let side = (unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }).max(1) as u32;
    if src_w == 0 || src_h == 0 || rgba.len() < (src_w * src_h * 4) as usize {
        return HICON::default();
    }
    let mut pixels = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        let sy = ((y as u64 * src_h as u64) / side as u64) as u32;
        for x in 0..side {
            let sx = ((x as u64 * src_w as u64) / side as u64) as u32;
            let s = ((sy * src_w + sx) * 4) as usize;
            let d = ((y * side + x) * 4) as usize;
            pixels[d] = rgba[s + 2];
            pixels[d + 1] = rgba[s + 1];
            pixels[d + 2] = rgba[s];
            pixels[d + 3] = rgba[s + 3];
        }
    }
    make_hicon_bgra(side, &pixels)
}

fn make_hicon_bgra(side: u32, pixels: &[u8]) -> HICON {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side as i32,
            // Top-down, as the pixels are.
            biHeight: -(side as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: the header describes a DIB section of `side * side` 32-bit
    // pixels, which it allocates and `bits` points to; the bitmaps are
    // released once the icon has copied them.
    unsafe {
        let Ok(color) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color.0));
            return HICON::default();
        }
        let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), pixels.len());
        out.copy_from_slice(pixels);
        // A 32-bit color bitmap carries the alpha, so the mask stays empty.
        let mask = CreateBitmap(side as i32, side as i32, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        });
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color.0));
        icon.unwrap_or_default()
    }
}
