//! Shared CPUI controls: static (animation-free) counterparts of the NSH
//! components in `src/ui/components.rs`, built on `ui_shared::tokens`.
//! Every action returns `clicked()`/`changed()` so callers stay in charge
//! of state updates.

use crate::ui_cpui::theme::Palette;
use crate::ui_shared::tokens;
use cpui::{Bitmap, Color, Container, Place, Rect, Response, Sizing, Style, Ui};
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

/// Instant (animation-free) hover/pressed looks for a custom container,
/// mirroring the NSH `.hover(..).active(opacity)` pair: with theme motion
/// at 0 the look snaps, never animates. `pressed_opacity` of `None` keeps
/// the fill solid while pressed (NSH selected rows only fade the fill).
pub fn hover_look<'u, 'a>(
    container: Container<'u, 'a>,
    bg: Color,
    pressed_opacity: Option<f32>,
) -> Container<'u, 'a> {
    let container = container.hover(move |s| s.bg(bg));
    match pressed_opacity {
        Some(opacity) => container.active(move |s| s.opacity(opacity)),
        None => container,
    }
}

/// NSH `interactive`/`row_button` look: `hover_fill` on hover, pressed at
/// `PRESSED_OPACITY`. Apply to clickable rows, cards and nav entries whose
/// resting fill sits on a surface or the rail.
pub fn hover_fill_look<'u, 'a>(container: Container<'u, 'a>, pal: &Palette) -> Container<'u, 'a> {
    hover_look(container, pal.hover_fill, Some(tokens::PRESSED_OPACITY))
}

/// Sidebar-rail look: `rail_hover` on hover (NSH `nav_button_bare`).
pub fn rail_hover_look<'u, 'a>(container: Container<'u, 'a>, pal: &Palette) -> Container<'u, 'a> {
    hover_look(container, pal.rail_hover, Some(tokens::PRESSED_OPACITY))
}

/// Transparent click surface covering its (relative) parent container.
/// Uses the `Link` button variant, which never paints a background: a
/// `Ghost` variant would paint the theme hover fill *over* the content
/// beneath it. Pair with [`hover_fill_look`] (or a rail/selected look) on
/// the parent so the hover paint comes from the container itself.
pub fn overlay_click(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    overlay_response(ui, label, enabled, None).clicked()
}

/// [`overlay_click`] returning the full response, for context menus and
/// disabled-state handling at whole-row/card click targets.
pub fn overlay_response(
    ui: &mut Ui<'_>,
    label: &str,
    enabled: bool,
    tooltip: Option<String>,
) -> Response {
    let mut response = None;
    ui.container(Style::default().absolute().inset(0.0))
        .children(|ui| {
            let mut button = ui
                .button("")
                .link()
                .w(Sizing::FILL)
                .disabled(!enabled)
                .aria_label(label.to_owned());
            if let Some(tip) = &tooltip {
                button = button.tooltip(tip.clone());
            }
            response = Some(button.response());
        });
    response.expect("overlay button")
}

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
    // NSH `setting_toggle`/`switch_tile`: the whole row hovers with
    // `hover_fill`; a disabled row dims its text to the muted tone
    // (NSH applies DISABLED_OPACITY to the row).
    let label_color = if enabled { pal.ink } else { pal.muted };
    let mut changed = false;
    let container = ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(44.0)
            .gap(12.0)
            .rounded(tokens::CONTROL_RADIUS)
            .items_center()
            .justify_between(),
    );
    let container = if enabled {
        hover_fill_look(container, pal)
    } else {
        container
    };
    container.children(|ui| {
        ui.column().gap(2.0).children(|ui| {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(label_color);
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
    let _ = pal;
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
    // NSH `row_button`/`setting_nav`: whole row hover with `hover_fill`.
    hover_fill_look(
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .min_h(44.0)
                .gap(8.0)
                .px(10.0)
                .mx(-10.0)
                .rounded(tokens::CONTROL_RADIUS)
                .items_center()
                .justify_between(),
        ),
        pal,
    )
    .children(|ui| {
        ui.text(label.to_owned()).text_size(tokens::TEXT_BODY);
        // Value sits right-aligned next to the single trailing chevron
        // (NSH `justify_between` rows), never clustered beside the title.
        ui.row().gap(8.0).items_center().children(|ui| {
            if let Some(meta) = meta {
                ui.text(meta.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
            ui.text("›".to_owned())
                .text_size(tokens::TEXT_BODY)
                .text_color(pal.muted);
        });
        clicked = overlay_click(ui, label, true);
    });
    clicked
}

pub fn b4_nav_sub(ui: &mut Ui<'_>, pal: &Palette, label: &str, meta: Option<&str>) -> bool {
    // Stacked nav row (NSH setting_nav): title over subtitle, chevron right;
    // the whole row hovers with `hover_fill`.
    let mut clicked = false;
    hover_fill_look(
        ui.container(
            Style::row()
                .w(Sizing::FILL)
                .min_h(44.0)
                .gap(8.0)
                .px(10.0)
                .mx(-10.0)
                .rounded(tokens::CONTROL_RADIUS)
                .items_center()
                .justify_between(),
        ),
        pal,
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
        ui.text("›".to_owned())
            .text_size(tokens::TEXT_BODY)
            .text_color(pal.muted);
        clicked = overlay_click(ui, label, true);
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
                // `max_h`, not a fixed height: the panel wraps its content
                // compactly and only scrolls when content exceeds the cap.
                ui.scroll()
                    .w(Sizing::FILL)
                    .max_h(max_h - 40.0)
                    .children(|ui| {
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
