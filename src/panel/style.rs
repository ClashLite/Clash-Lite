use super::*;

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub dark: bool,
    pub ink: u32,
    pub muted: u32,
    pub edge: u32,
    pub blue: u32,
    pub mint: u32,
    pub warn: u32,
}
pub(super) fn row() -> gpui::Div {
    div().flex().items_center().gap_3()
}
pub(super) fn col() -> gpui::Div {
    div().flex().flex_col().min_w_0()
}
pub(super) fn title(size: f32) -> gpui::Div {
    div().font_weight(FontWeight::SEMIBOLD).text_size(px(size))
}
impl Theme {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                ink: 0xf4f4f6,
                muted: 0xa3a6b2,
                edge: 0xffffff16,
                blue: 0x98baff,
                mint: 0x65d8c1,
                warn: 0xff958b,
            }
        } else {
            Self {
                dark,
                ink: 0x20212b,
                muted: 0x585f71,
                edge: 0x20335b1c,
                blue: 0x325fc0,
                mint: 0x047760,
                warn: 0xb43d38,
            }
        }
    }
    pub fn small(self) -> gpui::Div {
        div().text_size(px(13.)).text_color(rgb(self.muted))
    }
    pub fn line(self) -> gpui::Div {
        div().h(px(1.)).bg(rgba(self.edge)).flex_none()
    }
    pub fn card(self) -> gpui::Div {
        col()
            .flex_none()
            .gap_4()
            .p_5()
            .rounded(px(24.))
            .border_1()
            .border_color(rgba(self.edge))
            .bg(linear_gradient(
                155.,
                linear_color_stop(rgba(if self.dark { 0x222329db } else { 0xffffffdf }), 0.),
                linear_color_stop(rgba(if self.dark { 0x19191ed9 } else { 0xffffff94 }), 1.),
            ))
    }
    pub fn control(self) -> gpui::Div {
        row()
            .flex_none()
            .h(px(40.))
            .px_4()
            .rounded(px(16.))
            .border_1()
            .border_t(px(1.5))
            .border_color(rgba(if self.dark { 0xffffff1c } else { self.edge }))
            .bg(rgb(if self.dark { 0x18181b } else { 0xffffff }))
            .font_weight(FontWeight::MEDIUM)
    }
    pub fn button(
        self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        action: impl Fn(&mut App) + 'static,
    ) -> impl IntoElement {
        self.control()
            .id(id)
            .justify_center()
            .gap_2()
            .when(label == "停止", |b| {
                b.bg(rgb(0xc73742))
                    .border_color(rgb(0xc73742))
                    .text_color(rgb(0xffffff))
            })
            .when(id == "power", |b| {
                b.child(icon(
                    Icon::Power,
                    if label == "停止" {
                        0xffffff
                    } else {
                        self.ink
                    },
                ))
            })
            .child(label)
            .when(!enabled, |b| b.opacity(0.5))
            .when(enabled, |b| {
                b.cursor_pointer()
                    .hover(move |x| {
                        x.bg(rgb(if label == "停止" {
                            0xab2432
                        } else if self.dark {
                            0x303037
                        } else {
                            0xeff4ff
                        }))
                    })
                    .active(|x| x.opacity(0.8))
                    .on_click(move |_, _, cx| action(cx))
            })
    }
}

pub(super) fn caret(t: Theme) -> gpui::Div {
    div()
        .flex_none()
        .w(px(2.))
        .h(px(18.))
        .rounded_full()
        .bg(rgb(t.blue))
}
pub(super) fn field_text(
    t: Theme,
    value: String,
    hint: &'static str,
    active: bool,
    selected: bool,
) -> gpui::Div {
    let empty = value.is_empty();
    row()
        .flex_1()
        .min_w_0()
        .gap_0()
        .overflow_hidden()
        .when(active && empty, |v| v.child(caret(t)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(rgb(if empty { t.muted } else { t.ink }))
                .when(selected && active, |v| v.bg(rgba(0x458aff42)))
                .child(if empty { hint.to_owned() } else { value }),
        )
        .when(active && !empty, |v| v.child(caret(t)))
}

pub(super) fn bars(color: u32, strength: usize) -> gpui::Div {
    row()
        .items_end()
        .h(px(10.))
        .gap(px(1.5))
        .children((0..4).map(|i| {
            div()
                .rounded(px(1.))
                .w(px(2.5))
                .h(px(4. + i as f32 * 2.))
                .bg(rgb(color))
                .when(i >= strength, |v| v.opacity(0.25))
        }))
}
pub(super) fn signal(t: Theme, delay: Option<u64>) -> (String, u32, usize) {
    match delay {
        None => ("—".into(), t.muted, 0),
        Some(0) => ("超时".into(), t.warn, 0),
        Some(ms @ 1..=99) => (
            format!("{ms} ms"),
            if t.dark { 0x59dc97 } else { 0x08783d },
            4,
        ),
        Some(ms @ 100..=299) => (format!("{ms} ms"), t.blue, 3),
        Some(ms @ 300..=500) => (
            format!("{ms} ms"),
            if t.dark { 0xffd447 } else { 0xa47500 },
            2,
        ),
        Some(ms) => (format!("{ms} ms"), t.warn, 1),
    }
}

#[cfg(windows)]
pub(super) fn sync_caption(window: &Window, theme: Theme, background: u32) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = win32.hwnd.get() as *mut std::ffi::c_void;
    // COLORREF stores red in the least significant byte.
    let colorref = |rgb: u32| rgb.swap_bytes() >> 8;
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(theme.dark)),
        (DWMWA_CAPTION_COLOR, colorref(background)),
        (DWMWA_TEXT_COLOR, colorref(theme.ink)),
    ] {
        // Older Windows versions can support dark mode without custom colors.
        // SAFETY: the borrowed HWND belongs to this window and each attribute
        // reads one 32-bit BOOL or COLORREF synchronously.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                std::ptr::from_ref(&value).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
    true
}
