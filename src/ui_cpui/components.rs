//! Shared CPUI controls: static (animation-free) counterparts of the NSH
//! components in `src/ui/components.rs`, built on `ui_shared::tokens`.
//! Every action returns `clicked()`/`changed()` so callers stay in charge
//! of state updates.

use crate::ui_cpui::theme::Palette;
use crate::ui_shared::tokens;
use cpui::{Bitmap, Color, Place, Rect, Sizing, Style, Ui};
use std::collections::HashMap;

fn col(rgb: u32) -> Color {
    Color::hex(rgb)
}

/// Rgba cache for SVG icons/flags, backed by `ui_shared::raster`'s LRU.
#[derive(Default)]
pub struct IconCache {
    map: HashMap<(String, u32, [u8; 4]), Bitmap>,
}

impl IconCache {
    pub fn bitmap(
        &mut self,
        key: &str,
        svg: &str,
        size_px: u32,
        tint: Option<Color>,
    ) -> Option<Bitmap> {
        let tint8 = tint.map(|c| {
            [
                (c.r * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.b * 255.0).round() as u8,
                (c.a * 255.0).round() as u8,
            ]
        });
        let cache_key = (key.to_owned(), size_px, tint8.unwrap_or([0, 0, 0, 255]));
        if let Some(bitmap) = self.map.get(&cache_key) {
            return Some(bitmap.clone());
        }
        let buffer = crate::ui_shared::raster::rasterize_svg(key, svg, size_px, size_px, tint8)?;
        let bitmap = Bitmap::from_rgba(buffer.width, buffer.height, buffer.bytes.clone())?;
        self.map.insert(cache_key, bitmap.clone());
        Some(bitmap)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

// --- Containers -----------------------------------------------------------

pub fn card(ui: &mut Ui<'_>, pal: &Palette, content: impl FnOnce(&mut Ui<'_>)) {
    card_tinted(ui, pal, pal.surface, pal.edge, content);
}

pub fn card_tinted(
    ui: &mut Ui<'_>,
    pal: &Palette,
    bg: Color,
    border: Color,
    content: impl FnOnce(&mut Ui<'_>),
) {
    let _ = pal;
    ui.container(
        Style::column()
            .w(Sizing::FILL)
            .p(16.0)
            .gap(12.0)
            .rounded(tokens::CARD_RADIUS)
            .bg(bg)
            .border(1.0, border),
    )
    .children(content);
}

pub fn section_header(
    ui: &mut Ui<'_>,
    pal: &Palette,
    heading: &str,
    meta: Option<&str>,
    trailing: impl FnOnce(&mut Ui<'_>),
) {
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.heading(heading.to_owned());
            if let Some(meta) = meta {
                ui.text(meta.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
        trailing(ui);
    });
}

pub fn toolbar(ui: &mut Ui<'_>, _pal: &Palette, content: impl FnOnce(&mut Ui<'_>)) {
    ui.column().gap(8.0).children(content);
}

pub fn divider(ui: &mut Ui<'_>, pal: &Palette) {
    ui.container(Style::row().w(Sizing::FILL).h(1.0).bg(pal.edge))
        .children(|_| {});
}

// --- Buttons --------------------------------------------------------------

pub fn primary_action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    ui.button(label.to_owned())
        .primary()
        .disabled(!enabled)
        .clicked()
}

pub fn action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    ui.button(label.to_owned())
        .outline()
        .disabled(!enabled)
        .clicked()
}

pub fn ghost_action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    ui.button(label.to_owned())
        .ghost()
        .disabled(!enabled)
        .clicked()
}

pub fn danger_action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    ui.button(label.to_owned())
        .danger()
        .disabled(!enabled)
        .clicked()
}

pub fn compact(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    ui.button(label.to_owned())
        .outline()
        .small()
        .disabled(!enabled)
        .clicked()
}

/// Pure-icon button by glyph text; `label` is the tooltip + a11y name.
pub fn icon_button(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    glyph: &str,
    label: &str,
    enabled: bool,
    selected: bool,
) -> bool {
    let mut button = ui
        .button(glyph.to_owned())
        .aria_label(label.to_owned())
        .tooltip(label.to_owned())
        .disabled(!enabled);
    button = if selected {
        button.primary()
    } else {
        button.ghost()
    };
    button.small().clicked()
}

pub fn filter_chip(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    label: &str,
    selected: bool,
    enabled: bool,
) -> bool {
    let mut button = ui
        .button(label.to_owned())
        .small()
        .disabled(!enabled)
        .aria_label(label.to_owned());
    button = if selected {
        button.primary()
    } else {
        button.outline()
    };
    button.clicked()
}

// --- Selection controls ---------------------------------------------------

/// Capsule segmented bar with instant (animation-free) selection.
pub fn segmented_bar(
    ui: &mut Ui<'_>,
    pal: &Palette,
    aria_label: &str,
    value: &mut usize,
    items: &[&str],
) -> bool {
    // NSH sliding segmented: control-fill pill track, primary-fill selected
    // pill, one RadioButton-role stop per item.
    let mut changed = false;
    ui.container(
        Style::row()
            .gap(2.0)
            .p(2.0)
            .rounded(tokens::PILL_RADIUS)
            .bg(pal.control)
            .border(1.0, pal.edge)
            .items_center(),
    )
    .children(|ui| {
        for (i, item) in items.iter().enumerate() {
            let selected = *value == i;
            let mut button = ui
                .button((*item).to_owned())
                .small()
                .aria_label((*item).to_owned())
                .aria_description(aria_label.to_owned())
                .aria_role(cpui::accesskit::Role::RadioButton);
            button = if selected {
                button.primary()
            } else {
                button.ghost()
            };
            if button.clicked() && !selected {
                *value = i;
                changed = true;
            }
        }
    });
    changed
}

pub fn dropdown(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    aria_label: &str,
    value: &mut usize,
    options: &[(usize, String)],
) -> bool {
    ui.select(value, options)
        .aria_label(aria_label.to_owned())
        .changed()
}

pub fn switch(ui: &mut Ui<'_>, _pal: &Palette, label: &str, on: &mut bool, enabled: bool) -> bool {
    ui.switch(on, label.to_owned()).disabled(!enabled).changed()
}

pub fn switch_tile(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    detail: &str,
    on: &mut bool,
    enabled: bool,
) -> bool {
    let mut changed = false;
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(44.0)
            .gap(12.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.column().gap(2.0).children(|ui| {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.ink);
            if !detail.is_empty() {
                ui.text(detail.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
        changed = switch(ui, pal, "", on, enabled);
    });
    changed
}

/// Home proxy/TUN switch in the three `ProxySwitchStyle` presentations.
/// Wave 1 renders all three from the same tile row (style differences are
/// refined with the home page in Wave 2); the bool is the new state.
pub fn proxy_switch(
    ui: &mut Ui<'_>,
    pal: &Palette,
    style: clashlite::preferences::ProxySwitchStyle,
    label: &str,
    detail: &str,
    on: &mut bool,
    enabled: bool,
) -> bool {
    use clashlite::preferences::ProxySwitchStyle;
    match style {
        ProxySwitchStyle::Standard | ProxySwitchStyle::Detailed => {
            switch_tile(ui, pal, label, detail, on, enabled)
        }
        ProxySwitchStyle::Compact => {
            let mut changed = false;
            ui.container(
                Style::row()
                    .gap(8.0)
                    .items_center()
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.control)
                    .border(1.0, pal.edge)
                    .px(10.0)
                    .h(tokens::BTN_H),
            )
            .children(|ui| {
                ui.text(label.to_owned()).text_size(tokens::TEXT_SMALL);
                changed = switch(ui, pal, "", on, enabled);
            });
            changed
        }
    }
}

// --- Text fields ----------------------------------------------------------

pub fn field(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    value: &mut String,
    hint: &str,
    _invalid: bool,
) -> bool {
    ui.text_input(value).placeholder(hint.to_owned()).changed()
}

pub fn masked_field(ui: &mut Ui<'_>, pal: &Palette, value: &mut String, hint: &str) -> bool {
    ui.text_input(value)
        .placeholder(hint.to_owned())
        .password()
        .changed()
        && {
            let _ = pal;
            true
        }
}

pub fn search_field(ui: &mut Ui<'_>, _pal: &Palette, value: &mut String, hint: &str) -> bool {
    ui.text_input(value)
        .placeholder(hint.to_owned())
        .w(Sizing::FILL)
        .changed()
}

pub fn multiline_field(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    value: &mut String,
    hint: &str,
    rows: u32,
    mono: bool,
) -> bool {
    let input = ui
        .textarea(value)
        .placeholder(hint.to_owned())
        .multiline(rows);
    let input = if mono { input.mono() } else { input };
    input.changed()
}

// --- Split / setting rows -------------------------------------------------

/// Wide: left column 22% clamped to 118-180px, right column fills.
/// Below 520px the columns stack.
pub fn split_section(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    width: f32,
    left: impl FnOnce(&mut Ui<'_>),
    right: impl FnOnce(&mut Ui<'_>),
) {
    if width < 520.0 {
        ui.column().gap(12.0).children(|ui| {
            left(ui);
            right(ui);
        });
    } else {
        let left_w = (width * 0.22).clamp(118.0, 180.0);
        ui.row().w(Sizing::FILL).gap(16.0).children(|ui| {
            ui.container(Style::column().w(left_w).gap(8.0))
                .children(|ui| {
                    left(ui);
                });
            ui.container(Style::column().fill().gap(8.0))
                .children(|ui| {
                    right(ui);
                });
        });
    }
}

pub fn b4_toggle(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    detail: Option<&str>,
    on: &mut bool,
    enabled: bool,
) -> bool {
    switch_tile(ui, pal, label, detail.unwrap_or(""), on, enabled)
}

pub fn b4_row(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    subtitle: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(44.0)
            .gap(12.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.column().gap(2.0).children(|ui| {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.ink);
            if let Some(sub) = subtitle.filter(|s| !s.is_empty()) {
                ui.text(sub.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
        control(ui);
    });
}

pub fn b4_nav(ui: &mut Ui<'_>, pal: &Palette, label: &str, meta: Option<&str>) -> bool {
    let mut clicked = false;
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(44.0)
            .gap(8.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.text(label.to_owned()).text_size(tokens::TEXT_BODY);
            if let Some(meta) = meta {
                ui.text(meta.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
        clicked = ui
            .button("›".to_owned())
            .ghost()
            .aria_label(label.to_owned())
            .clicked();
    });
    clicked
}

pub fn b4_nav_sub(ui: &mut Ui<'_>, pal: &Palette, label: &str, meta: Option<&str>) -> bool {
    // Stacked nav row (NSH setting_nav): title over subtitle, chevron right.
    let mut clicked = false;
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(44.0)
            .gap(8.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.column().gap(2.0).children(|ui| {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .font_semibold()
                .text_color(pal.ink);
            if let Some(meta) = meta {
                ui.text(meta.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
        });
        clicked = ui
            .button("›".to_owned())
            .ghost()
            .small()
            .aria_label(label.to_owned())
            .clicked();
    });
    clicked
}

pub fn b4_info_row(ui: &mut Ui<'_>, pal: &Palette, label: &str, value: &str) {
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(36.0)
            .gap(12.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.text(value.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.ink);
    });
}

// --- Dialogs / badges / rows ----------------------------------------------

/// Window-covering modal layer: translucent scrim over the whole window,
/// panel centered horizontally and vertically, scrolling internally when
/// taller than the window (mirrors the NSH `modal_frame`). Declaring it
/// anywhere places it over the page, independent of scroll position.
pub fn overlay_panel(
    ui: &mut Ui<'_>,
    pal: &Palette,
    max_w: f32,
    content: impl FnOnce(&mut Ui<'_>),
) {
    let (ww, wh) = ui.window_size();
    let panel_w = max_w.min((ww - 32.0).max(240.0));
    let max_h = (wh - 32.0).max(200.0);
    ui.overlay(Place::Fill)
        .w(Sizing::FILL)
        .h(Sizing::FILL)
        .bg(Color::hex(0x000000).alpha(0.47))
        .items_center()
        .justify_center()
        .p(16.0)
        .children(|ui| {
            ui.container(
                Style::column()
                    .w(panel_w)
                    .max_h(max_h)
                    .p(20.0)
                    .gap(16.0)
                    .rounded(tokens::CARD_RADIUS)
                    .bg(pal.surface)
                    .border(1.0, pal.edge),
            )
            .children(|ui| {
                ui.scroll().w(Sizing::FILL).h(max_h - 40.0).children(|ui| {
                    ui.column().w(Sizing::FILL).gap(16.0).children(content);
                });
            });
        });
}

pub fn modal_shell(
    ui: &mut Ui<'_>,
    pal: &Palette,
    title: &str,
    content: impl FnOnce(&mut Ui<'_>),
    footer: impl FnOnce(&mut Ui<'_>),
) {
    overlay_panel(ui, pal, 560.0, |ui| {
        ui.heading(title.to_owned());
        content(ui);
        dialog_footer(ui, pal, footer);
    });
}

pub fn dialog_footer(ui: &mut Ui<'_>, _pal: &Palette, actions: impl FnOnce(&mut Ui<'_>)) {
    ui.row()
        .w(Sizing::FILL)
        .gap(8.0)
        .justify_end()
        .children(actions);
}

pub fn status_dot(ui: &mut Ui<'_>, color: Color, size: f32) {
    ui.canvas(size, size).paint(move |p| {
        p.rounded(Rect::new(0.0, 0.0, size, size), size / 2.0, color);
    });
}

pub fn status_badge(ui: &mut Ui<'_>, pal: &Palette, label: &str, color: Color, with_dot: bool) {
    ui.container(
        Style::row()
            .gap(6.0)
            .items_center()
            .rounded(tokens::PILL_RADIUS)
            .bg(pal.surface_alt)
            .border(1.0, pal.edge)
            .px(8.0)
            .py(3.0),
    )
    .children(|ui| {
        if with_dot {
            status_dot(ui, color, 8.0);
        }
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(color);
    });
}

pub fn tag(ui: &mut Ui<'_>, pal: &Palette, label: &str, color: Color) {
    ui.container(
        Style::row()
            .rounded(tokens::CHIP_RADIUS)
            .bg(pal.surface_alt)
            .px(6.0)
            .py(2.0),
    )
    .children(|ui| {
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_CAPTION)
            .text_color(color);
    });
}

pub fn info_row(ui: &mut Ui<'_>, pal: &Palette, label: &str, value: &str, divided: bool) {
    if divided {
        divider(ui, pal);
    }
    b4_info_row(ui, pal, label, value);
}

/// Rasterized SVG image (icons, flags, site marks, illustrations).
pub fn svg_icon(
    ui: &mut Ui<'_>,
    cache: &mut IconCache,
    key: &str,
    svg: &str,
    size_px: u32,
    tint: Option<Color>,
) {
    if let Some(bitmap) = cache.bitmap(key, svg, size_px, tint) {
        ui.image(&bitmap)
            .size(size_px as f32, size_px as f32)
            .alt(key.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_cache_rasterizes_once() {
        let mut cache = IconCache::default();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6" fill="#ff0000"/></svg>"##;
        let first = cache.bitmap("k", svg, 20, None).expect("bitmap");
        assert_eq!(first.size(), (20, 20));
        assert_eq!(cache.len(), 1);
        let second = cache.bitmap("k", svg, 20, None).expect("cached");
        assert_eq!(second.size(), (20, 20));
        assert_eq!(cache.len(), 1);
        assert!(cache.bitmap("k", svg, 20, Some(col(0x0000ff))).is_some());
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn palette_colors_come_from_tokens() {
        let palette = Palette::new(false, None);
        assert_eq!(palette.surface, col(tokens::SURFACE.light));
        assert_eq!(palette.rail, col(tokens::RAIL.light));
        let dark = Palette::new(true, None);
        assert_eq!(dark.ink, col(tokens::INK.dark));
    }
}
