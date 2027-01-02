//! Shared CPUI controls: counterparts of the NSH components in
//! `src/ui/components.rs`, built on `ui_shared::tokens`. Tier-1 motion
//! (toggle thumbs, sliding segmented pills) runs on the shared pill
//! spring; with theme motion off (`motion = 0.0`, preview/tests) every
//! spring snaps straight to its target.
//! Every action returns `clicked()`/`changed()` so callers stay in charge
//! of state updates.

use crate::ui_cpui::theme::{self, Palette, weight_medium, weight_semibold};
use crate::ui_shared::tokens;
use cpui::{Bitmap, Color, Container, CursorIcon, Place, Rect, Response, Sizing, Style, Ui};
use std::collections::HashMap;

fn col(rgb: u32) -> Color {
    Color::hex(rgb)
}

/// Rgba cache for SVG icons/flags, backed by `ui_shared::raster`'s LRU.
type IconCacheKey = (String, u32, u32, [u8; 4]);
type IconCacheEntry = (String, Bitmap);

#[derive(Default)]
pub struct IconCache {
    map: HashMap<IconCacheKey, IconCacheEntry>,
}

impl IconCache {
    pub fn bitmap(
        &mut self,
        key: &str,
        svg: &str,
        size_px: u32,
        tint: Option<Color>,
    ) -> Option<Bitmap> {
        self.bitmap_rect(key, svg, size_px, size_px, tint)
    }

    pub fn bitmap_rect(
        &mut self,
        key: &str,
        svg: &str,
        w_px: u32,
        h_px: u32,
        tint: Option<Color>,
    ) -> Option<Bitmap> {
        self.bitmap_rect_inner(key, svg, w_px, h_px, tint, false)
    }

    /// Rasterizes `svg` covering `w_px` x `h_px` aligned to the right edge
    /// (matching SVG `preserveAspectRatio="xMaxYMid slice"`).
    pub fn bitmap_rect_cover_right(
        &mut self,
        key: &str,
        svg: &str,
        w_px: u32,
        h_px: u32,
        tint: Option<Color>,
    ) -> Option<Bitmap> {
        self.bitmap_rect_inner(key, svg, w_px, h_px, tint, true)
    }

    fn bitmap_rect_inner(
        &mut self,
        key: &str,
        svg: &str,
        w_px: u32,
        h_px: u32,
        tint: Option<Color>,
        cover_right: bool,
    ) -> Option<Bitmap> {
        let tint8 = tint.map(|c| {
            [
                (c.r * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.b * 255.0).round() as u8,
                (c.a * 255.0).round() as u8,
            ]
        });
        let full_key = if cover_right {
            format!("cover-r:{key}")
        } else {
            key.to_owned()
        };
        let cache_key = (full_key, w_px, h_px, tint8.unwrap_or([0, 0, 0, 255]));
        if let Some((cached_svg, bitmap)) = self.map.get(&cache_key)
            && cached_svg == svg
        {
            return Some(bitmap.clone());
        }
        let buffer = if cover_right {
            crate::ui_shared::raster::rasterize_svg_cover_right(key, svg, w_px, h_px, tint8)?
        } else {
            crate::ui_shared::raster::rasterize_svg(key, svg, w_px, h_px, tint8)?
        };
        let bitmap = Bitmap::from_rgba(
            buffer.width,
            buffer.height,
            std::sync::Arc::clone(&buffer.bytes),
        )?;
        self.map.insert(cache_key, (svg.to_owned(), bitmap.clone()));
        Some(bitmap)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

// --- Typography -----------------------------------------------------------
// NSH type hierarchy (`src/ui/components.rs` + `ui_shared::tokens`): every
// role pins size *and* weight, so headings never fall back to the thin
// uniform Regular the framework defaults to.

/// Shared page header row height so switching tabs never shifts the title.
pub const PAGE_HEADER_H: f32 = 36.0;

/// Page title: `TEXT_PAGE` (20) SemiBold in ink (NSH page headers).
pub fn page_title(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_PAGE)
        .font_weight(weight_semibold())
        .text_color(pal.ink);
}

/// Crisp 15px vector chevron (no `IconCache` needed, so `b4_nav` keeps
/// its settings-facing signature): 1.6px stroke in `pal.muted`.
pub fn chevron_right(ui: &mut Ui<'_>, pal: &Palette) {
    let color = pal.muted;
    ui.canvas(15.0, 15.0).paint(move |p| {
        p.line((5.0, 3.5), (10.0, 7.5), 1.6, color);
        p.line((10.0, 7.5), (5.0, 11.5), 1.6, color);
    });
}

/// Crisp 15px vector chevron-down, stroke in `pal.muted`.
pub fn chevron_down(ui: &mut Ui<'_>, pal: &Palette) {
    let color = pal.muted;
    ui.canvas(15.0, 15.0).paint(move |p| {
        p.line((3.5, 5.0), (7.5, 10.0), 1.6, color);
        p.line((7.5, 10.0), (11.5, 5.0), 1.6, color);
    });
}

/// Card/section heading: `TEXT_TITLE` (15) SemiBold in ink
/// (NSH `section_header` uses `weight_semibold()` at `TEXT_TITLE`).
pub fn card_title(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_TITLE)
        .font_weight(weight_semibold())
        .text_color(pal.ink);
}

/// Section label: `TEXT_BODY` (13.5) SemiBold in ink.
pub fn section_label(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_BODY)
        .font_weight(weight_semibold())
        .text_color(pal.ink);
}

/// Row label: `TEXT_BODY` (13.5) Medium in ink.
pub fn row_label(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_BODY)
        .font_weight(weight_medium())
        .text_color(pal.ink);
}

/// Muted caption: `TEXT_CAPTION` (11.5) in muted.
pub fn muted_caption(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    ui.text(text.to_owned())
        .text_size(tokens::TEXT_CAPTION)
        .text_color(pal.muted);
}

// --- Containers -----------------------------------------------------------

/// Hover/pressed looks for a custom container, mirroring the NSH
/// `.hover(..).active(opacity)` pair (the framework fades the fill when
/// theme motion is on, and snaps when it is 0). `pressed_opacity` of
/// `None` keeps the fill solid while pressed (NSH selected rows only
/// fade the fill).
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
    overlay_button(ui, label, enabled, tooltip, None, None, None)
}

/// Transparent overlay button with an optional a11y role/description/value,
/// for custom-drawn stops and switches that keep the native button's
/// keyboard activation, focus ring and disabled handling.
fn overlay_button(
    ui: &mut Ui<'_>,
    label: &str,
    enabled: bool,
    tooltip: Option<String>,
    role: Option<cpui::accesskit::Role>,
    description: Option<String>,
    value: Option<String>,
) -> Response {
    let mut response = None;
    let _ = tooltip;
    // `cpui::Button` locks its height to a single button row (~32px), so an
    // overlay button would leave the lower portion of tall cards/tiles
    // unclickable. Use a transparent full-bleed canvas instead so the hit
    // target, focus ring and pointer cursor cover 100% of the parent box.
    ui.container(Style::default().absolute().inset(0.0))
        .children(|ui| {
            let mut area = ui
                .canvas(Sizing::FILL, Sizing::FILL)
                .aria_role(role.unwrap_or(cpui::accesskit::Role::Button))
                .aria_label(label.to_owned());
            if let Some(desc) = &description {
                area = area.aria_description(desc.clone());
            }
            if let Some(val) = &value {
                area = area.aria_value(val.clone());
            }
            if enabled {
                area = area.focusable().keys(&[cpui::Key::Enter, cpui::Key::Space]);
            }
            let r = area.paint(|_| {});
            if enabled && r.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            response = Some(r);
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
    // NSH `section_header`: heading at TEXT_TITLE SemiBold; a short meta
    // (<= 32 chars) sits inline as a caption, a longer one gets its own
    // wrapping caption line below.
    let (inline, below) = match meta {
        Some(m) if m.chars().count() > 32 => (None, Some(m)),
        m => (m, None),
    };
    ui.container(Style::column().w(Sizing::FILL).gap(4.0))
        .children(|ui| {
            ui.container(Style::row().w(Sizing::FILL).gap(12.0).items_center())
                .children(|ui| {
                    card_title(ui, pal, heading);
                    if let Some(meta) = inline {
                        muted_caption(ui, pal, meta);
                    }
                    ui.spacer();
                    trailing(ui);
                });
            if let Some(meta) = below {
                muted_caption(ui, pal, meta);
            }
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
    let r = ui
        .button(label.to_owned())
        .primary()
        .disabled(!enabled)
        .response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
}

pub fn action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    let r = ui
        .button(label.to_owned())
        .outline()
        .disabled(!enabled)
        .response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
}

pub fn ghost_action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    let r = ui
        .button(label.to_owned())
        .ghost()
        .disabled(!enabled)
        .response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
}

pub fn danger_action(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    let r = ui
        .button(label.to_owned())
        .danger()
        .disabled(!enabled)
        .response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
}

/// Borderless icon+label action (NSH `ghost_action` geometry with a leading
/// glyph): 32px tall, 10px side padding, 7px icon gap, 15px icon, label at
/// TEXT_SMALL Medium in muted, `hover_fill` fill on hover. For `编辑卡片`,
/// `暂停`, `导出`, `清空` and similar toolbar actions.
pub fn ghost_icon_action(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut IconCache,
    key: &str,
    svg: &str,
    label: &str,
    enabled: bool,
) -> bool {
    icon_label_button(ui, pal, assets, key, svg, label, enabled, false)
}

/// Bordered icon+label action (NSH `action_icon`): `control` fill, 1px
/// `edge` border, 15px icon and TEXT_SMALL Medium label in ink.
pub fn icon_action(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut IconCache,
    key: &str,
    svg: &str,
    label: &str,
    enabled: bool,
) -> bool {
    icon_label_button(ui, pal, assets, key, svg, label, enabled, true)
}

#[allow(clippy::too_many_arguments)]
fn icon_label_button(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut IconCache,
    key: &str,
    svg: &str,
    label: &str,
    enabled: bool,
    bordered: bool,
) -> bool {
    let tint = if bordered { pal.ink } else { pal.muted };
    let bitmap = assets.bitmap(key, svg, 30, Some(tint));
    let mut style = Style::row()
        .h(tokens::BTN_H)
        .px(10.0)
        .gap(6.0)
        .rounded(tokens::CONTROL_RADIUS)
        .items_center()
        .justify_center();
    if bordered {
        style = style.bg(pal.control).border(1.0, pal.edge);
    }
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        hover_fill_look(container, pal)
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        if let Some(bitmap) = &bitmap {
            ui.image(bitmap).size(15.0, 15.0).alt(label.to_owned());
        }
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .font_weight(weight_medium())
            .text_color(tint);
        clicked = overlay_click(ui, label, enabled);
    });
    clicked
}

/// 32×32 round icon button: `control` fill, 1px `edge` border, pill radius,
/// 16px muted glyph, `hover_fill` on hover (NSH settings search button).
pub fn circle_icon_button(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut IconCache,
    key: &str,
    svg: &str,
    aria_label: &str,
    enabled: bool,
) -> bool {
    let bitmap = assets.bitmap(key, svg, 32, Some(pal.muted));
    let mut style = Style::row()
        .w(32.0)
        .h(32.0)
        .rounded(tokens::PILL_RADIUS)
        .bg(pal.control)
        .border(1.0, pal.edge)
        .items_center()
        .justify_center();
    if !enabled {
        style = style.opacity(tokens::DISABLED_OPACITY);
    }
    let container = ui.container(style);
    let container = if enabled {
        hover_fill_look(container, pal)
    } else {
        container
    };
    let mut clicked = false;
    container.children(|ui| {
        if let Some(bitmap) = &bitmap {
            ui.image(bitmap).size(16.0, 16.0).alt(aria_label.to_owned());
        }
        clicked = overlay_click(ui, aria_label, enabled);
    });
    clicked
}

pub fn compact(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    let r = ui
        .button(label.to_owned())
        .outline()
        .small()
        .disabled(!enabled)
        .response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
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
    let r = button.small().response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
}

/// Crisp 28×28 modal close button with clear border and ink glyph.
pub fn close_button(ui: &mut Ui<'_>, pal: &Palette, label: &str) -> bool {
    let mut clicked = false;
    hover_fill_look(
        ui.container(
            Style::row()
                .w(28.0)
                .h(28.0)
                .rounded(tokens::CONTROL_RADIUS)
                .bg(pal.control)
                .border(1.0, pal.edge)
                .items_center()
                .justify_center(),
        ),
        pal,
    )
    .children(|ui| {
        ui.text("✕".to_owned())
            .text_size(13.0)
            .font_weight(weight_medium())
            .text_color(pal.ink);
        clicked =
            overlay_button(ui, label, true, Some(label.to_owned()), None, None, None).clicked();
    });
    clicked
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
    let r = button.response();
    if enabled && r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.clicked()
}

/// Sets `CursorIcon::Pointer` when an interactive widget response is hovered.
pub fn pointer_cursor(ui: &mut Ui<'_>, resp: &Response, enabled: bool) {
    if enabled && resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
}

// --- Selection controls ---------------------------------------------------

/// Outer track padding of the segmented pill bar (see [`segmented_bar`]).
pub const SEGMENTED_TRACK_PAD: f32 = 3.0;
/// Default segmented bar height: the 32px `BTN_H` bar.
pub const SEGMENTED_BAR_H: f32 = tokens::BTN_H;
/// Compact segmented bar height.
pub const SEGMENTED_BAR_H_COMPACT: f32 = 28.0;
/// Hero (Home outbound mode) segmented bar height: NSH
/// `SegmentSize::Large` (44 total, 2px track pad + 1px border → 38 pill).
pub const SEGMENTED_BAR_H_HERO: f32 = 44.0;

/// Deterministic stop width, mirroring NSH `segment_width`: estimated text
/// width (6.7/ascii char, 12.6/other) plus 20px padding (36px with a leading
/// icon), ceiled; the hero bar uses equal 88px stops.
fn segment_stop_width(label: &str, has_icon: bool, hero: bool) -> f32 {
    if hero {
        return 88.0;
    }
    let text_w: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 7.4 } else { 14.0 })
        .sum();
    // Account for px(12)*2 (24px) or px(10)*2 + 14px icon + 6px gap (40px)
    // plus subpixel safety margin so CJK labels never wrap onto two lines.
    (text_w + if has_icon { 48.0 } else { 30.0 }).ceil()
}

/// True 999px capsule segmented bar with a sliding-pill spring selection.
///
/// Never built from `ui.button(..).primary()` — that forces the theme's
/// 8px boxy radius. One 999px `primary_fill` pill springs between the
/// stop geometries (drawn on a passive canvas behind the stops); each
/// stop is a transparent 999px-rounded container carrying a transparent
/// overlay button, so the pill is a real capsule at every size and the
/// a11y `RadioButton` semantics are unchanged. With theme motion off the
/// springs snap to the selected stop. Outer track: 999px radius,
/// `control` fill, 1px `edge` border, 3px padding; total height 32px
/// (`SEGMENTED_BAR_H`).
pub fn segmented_bar(
    ui: &mut Ui<'_>,
    pal: &Palette,
    aria_label: &str,
    value: &mut usize,
    items: &[&str],
) -> bool {
    let stops: Vec<(&str, Option<(&str, &str)>)> = items.iter().map(|item| (*item, None)).collect();
    segmented_bar_inner(ui, pal, None, aria_label, value, &stops, SEGMENTED_BAR_H)
}

/// [`segmented_bar`] with an optional leading SVG icon `(key, svg)` per stop
/// and a configurable total bar height: 28 compact, 32 default, 44 hero
/// (equal 88px stops, TEXT_BODY labels).
pub fn segmented_bar_icons(
    ui: &mut Ui<'_>,
    pal: &Palette,
    assets: &mut IconCache,
    aria_label: &str,
    value: &mut usize,
    items: &[(&str, Option<(&str, &str)>)],
    bar_height: f32,
) -> bool {
    segmented_bar_inner(ui, pal, Some(assets), aria_label, value, items, bar_height)
}

fn segmented_bar_inner(
    ui: &mut Ui<'_>,
    pal: &Palette,
    mut assets: Option<&mut IconCache>,
    aria_label: &str,
    value: &mut usize,
    items: &[(&str, Option<(&str, &str)>)],
    bar_height: f32,
) -> bool {
    if items.is_empty() {
        return false;
    }
    let hero = bar_height > SEGMENTED_BAR_H;
    let track_pad = if hero { 2.0 } else { SEGMENTED_TRACK_PAD };
    let stop_h = (bar_height - 2.0 * track_pad - 2.0).max(18.0);
    let text_size = if hero {
        tokens::TEXT_BODY
    } else {
        tokens::TEXT_SMALL
    };
    // Exact stop geometry: widths, then left offsets with the 2px gap
    // between stops (offsets are relative to the first stop's left edge).
    let widths: Vec<f32> = items
        .iter()
        .map(|(label, icon)| segment_stop_width(label, icon.is_some(), hero))
        .collect();
    let mut offsets: Vec<f32> = Vec::with_capacity(items.len());
    let mut acc = 0.0;
    for width in &widths {
        offsets.push(acc);
        acc += width + 2.0;
    }
    let target = (*value).min(items.len() - 1);
    // Sliding pill springs (shared NSH pill spring). A new key starts at
    // its target and motion-off snaps, keeping preview/tests exact.
    let pill_fill = pal.primary_fill;
    let pill_x = ui.spring_with(("seg-x", aria_label), offsets[target], theme::pill_spring());
    let pill_w = ui
        .spring_with(("seg-w", aria_label), widths[target], theme::pill_spring())
        .max(0.0);
    // Canvas coordinates are local to the track's border box: 1px border
    // plus the track padding precede the first stop.
    let pill_left = 1.0 + track_pad + pill_x;
    let pill_top = 1.0 + track_pad;
    let mut changed = false;
    ui.container(
        Style::row()
            .gap(2.0)
            .p(track_pad)
            .rounded(tokens::PILL_RADIUS)
            .bg(pal.control)
            .border(1.0, pal.edge)
            .items_center(),
    )
    .children(|ui| {
        // Sliding pill behind the stops: a passive (pointer-events-none)
        // canvas covering the whole track, first in paint order so the
        // stops' transparent fills and hover highlights draw over it.
        ui.container(Style::default().absolute().inset(0.0))
            .children(|ui| {
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .pointer_events_none()
                    .paint(move |p| {
                        p.rounded(
                            Rect::new(pill_left, pill_top, pill_w, stop_h),
                            tokens::PILL_RADIUS,
                            pill_fill,
                        );
                    });
            });
        for (i, (label, icon)) in items.iter().enumerate() {
            let selected = *value == i;
            let fg = if selected { pal.on_primary } else { pal.muted };
            let bitmap = match (assets.as_deref_mut(), icon) {
                (Some(cache), Some((key, svg))) => cache.bitmap(key, svg, 28, Some(fg)),
                _ => None,
            };
            let gap = if icon.is_some() { 6.0 } else { 8.0 };
            // No selected fill here: the sliding pill behind the stop
            // paints `primary_fill`; the stop itself stays transparent
            // (hover/pressed looks below still apply on top of it).
            let style = Style::row()
                .w(widths[i])
                .h(stop_h)
                .gap(gap)
                .px(if icon.is_some() { 10.0 } else { 12.0 })
                .rounded(tokens::PILL_RADIUS)
                .items_center()
                .justify_center();
            let container = ui.container(style);
            let container = if selected {
                hover_look(container, pal.primary_fill, Some(tokens::PRESSED_OPACITY))
            } else {
                hover_fill_look(container, pal)
            };
            let mut clicked = false;
            container.children(|ui| {
                if let Some(bitmap) = &bitmap {
                    ui.image(bitmap).size(14.0, 14.0).alt((*label).to_owned());
                }
                ui.text((*label).to_owned())
                    .text_size(text_size)
                    .font_weight(if selected {
                        weight_semibold()
                    } else {
                        weight_medium()
                    })
                    .text_color(fg);
                let response = overlay_button(
                    ui,
                    label,
                    true,
                    None,
                    Some(cpui::accesskit::Role::RadioButton),
                    Some(aria_label.to_owned()),
                    Some(if selected {
                        clashlite::i18n::t().common.on.to_owned()
                    } else {
                        clashlite::i18n::t().common.off.to_owned()
                    }),
                );
                clicked = response.clicked();
            });
            if clicked && !selected {
                *value = i;
                changed = true;
            }
        }
    });
    changed
}

/// Fixed-width dropdown (default [`tokens::DROPDOWN_WIDTH`] = 160, the NSH
/// settings-row width) so dropdowns in a column align uniformly instead of
/// shrinking to the selected label's width. The popup takes the trigger's
/// width and renders as the theme's menu panel: `surface` fill, 1px `edge`
/// border, 8px (`CONTROL_RADIUS`) corners, 4px padding, hover-filled rows
/// with a checkmark on the current option — the NSH popup look.
pub fn dropdown(
    ui: &mut Ui<'_>,
    pal: &Palette,
    aria_label: &str,
    value: &mut usize,
    options: &[(usize, String)],
) -> bool {
    dropdown_w(ui, pal, aria_label, value, options, tokens::DROPDOWN_WIDTH)
}

/// [`dropdown`] at an explicit fixed width.
pub fn dropdown_w(
    ui: &mut Ui<'_>,
    _pal: &Palette,
    aria_label: &str,
    value: &mut usize,
    options: &[(usize, String)],
    width: f32,
) -> bool {
    let r = ui
        .select(value, options)
        .w(width)
        .aria_label(aria_label.to_owned())
        .response();
    if r.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    r.changed()
}

/// NSH-exact toggle switch (`toggle_track` in `src/ui/components.rs`):
/// 40×22 track with 8px (`CONTROL_RADIUS`) corners and a 1px border, a
/// 19×18 white thumb (6px corners) with 3 grip bars that slides between
/// x=1.5 and x=18.5 under the shared pill spring, `|` in `on_primary`
/// when on, `○` ring when off. Track fill and edge blend with the same
/// spring progress; with theme motion off the spring snaps, so the
/// endpoints are pixel-identical either way.
/// Drawn crisply on a canvas; the transparent overlay button on top keeps
/// full click/keyboard/a11y (`Role::Switch` with on/off value) semantics.
pub fn toggle(ui: &mut Ui<'_>, pal: &Palette, label: &str, on: &mut bool, enabled: bool) -> bool {
    let is_on = *on;
    // Snappy pill spring (NSH `pill_spring`): thumb position and track
    // color share one progress value, clamped so a spring overshoot
    // never paints outside the track.
    let t = ui
        .spring_with(
            ("toggle", label),
            if is_on { 1.0 } else { 0.0 },
            theme::pill_spring(),
        )
        .clamp(0.0, 1.0);
    let track = pal.toggle_off_track.mix(pal.primary_fill, t);
    let track_edge = pal.toggle_off_edge.mix(pal.primary_fill, t);
    let thumb = pal.on_primary;
    let grip = pal.toggle_grip;
    let ring = pal.toggle_ring;
    let fade = if enabled {
        1.0
    } else {
        tokens::DISABLED_OPACITY
    };
    let thumb_x = 1.5 + t * (18.5 - 1.5);
    let mut changed = false;
    ui.container(
        Style::row()
            .w(40.0)
            .h(22.0)
            .rounded(tokens::CONTROL_RADIUS)
            .items_center()
            .justify_center(),
    )
    .children(|ui| {
        ui.canvas(40.0, 22.0).paint(move |p| {
            let at = |c: Color| c.alpha(fade);
            // Track: 1px edge ring around the fill.
            p.rounded(Rect::new(0.0, 0.0, 40.0, 22.0), 8.0, at(track_edge));
            p.rounded(Rect::new(1.0, 1.0, 38.0, 20.0), 7.0, at(track));
            if t > 0.0 {
                // Left vertical bar mark, fading in with the spring.
                p.rounded(Rect::new(8.0, 6.5, 1.6, 7.0), 1.0, thumb.alpha(fade * t));
            }
            if t < 1.0 {
                // Right hollow circle mark, fading out with the spring.
                p.circle((30.5, 11.0), 3.5, 1.4, ring.alpha(fade * (1.0 - t)));
            }
            // Thumb shadow, then the 19×18 white thumb with 3 grip bars.
            p.rounded(
                Rect::new(thumb_x, 2.0, 19.0, 18.0),
                6.0,
                Color::hex(0x000000).alpha(0.18 * fade),
            );
            p.rounded(Rect::new(thumb_x, 1.0, 19.0, 18.0), 6.0, at(thumb));
            for n in 0..3 {
                let gx = thumb_x + 6.0 + (n as f32) * 3.0;
                p.rounded(Rect::new(gx, 7.0, 1.0, 6.0), 1.0, at(grip));
            }
        });
        let t = clashlite::i18n::t();
        let (value_text, aria) = if is_on {
            (
                t.common.on,
                if label.is_empty() { t.common.on } else { label },
            )
        } else {
            (
                t.common.off,
                if label.is_empty() {
                    t.common.off
                } else {
                    label
                },
            )
        };
        let response = overlay_button(
            ui,
            aria,
            enabled,
            None,
            Some(cpui::accesskit::Role::Switch),
            None,
            Some(value_text.to_owned()),
        );
        if response.clicked() {
            *on = !is_on;
            changed = true;
        }
    });
    changed
}

pub fn switch(ui: &mut Ui<'_>, pal: &Palette, label: &str, on: &mut bool, enabled: bool) -> bool {
    toggle(ui, pal, label, on, enabled)
}

pub fn switch_tile(
    ui: &mut Ui<'_>,
    pal: &Palette,
    label: &str,
    detail: &str,
    on: &mut bool,
    enabled: bool,
) -> bool {
    // NSH `setting_toggle` row geometry: hover `hover_fill`, -10px bleed
    // with 10px padding, 10px vertical padding, label SemiBold, detail as
    // a muted/accent caption. The NSH-exact `toggle` track sits at the
    // trailing edge and carries the row's single Switch a11y node. A
    // disabled row dims.
    let is_on = *on;
    let mut changed = false;
    let mut container = ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(44.0)
            .gap(16.0)
            .px(10.0)
            .mx(-10.0)
            .py(10.0)
            .rounded(tokens::CONTROL_RADIUS)
            .items_center()
            .justify_between(),
    );
    if enabled {
        container = hover_fill_look(container, pal);
    } else {
        container = container.opacity(tokens::DISABLED_OPACITY);
    }
    container.children(|ui| {
        ui.column().gap(2.0).children(|ui| {
            ui.text(label.to_owned())
                .text_size(tokens::TEXT_BODY)
                .font_weight(weight_semibold())
                .text_color(pal.ink);
            if !detail.is_empty() {
                ui.text(detail.to_owned())
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(if is_on { pal.accent } else { pal.muted });
            }
        });
        changed = toggle(ui, pal, label, on, enabled);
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
                    .gap(12.0)
                    .items_center()
                    .justify_center()
                    .rounded(tokens::CONTROL_RADIUS)
                    .bg(pal.control)
                    .border(1.0, pal.edge)
                    .px(12.0)
                    .h(46.0),
            )
            .children(|ui| {
                ui.text(label.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .font_weight(weight_semibold())
                    .text_color(pal.ink);
                changed = toggle(ui, pal, label, on, enabled);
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
            chevron_right(ui, pal);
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
        chevron_right(ui, pal);
        clicked = overlay_click(ui, label, true);
    });
    clicked
}

pub fn b4_info_row(ui: &mut Ui<'_>, pal: &Palette, label: &str, value: &str) {
    ui.container(
        Style::row()
            .w(Sizing::FILL)
            .min_h(40.0)
            .gap(12.0)
            .items_center()
            .justify_between(),
    )
    .children(|ui| {
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_BODY)
            .text_color(pal.ink);
        ui.text(value.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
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
    let panel_w = max_w.min((ww - 48.0).max(240.0));
    let max_h = (wh * 0.88).min((wh - 64.0).max(200.0));
    ui.overlay(Place::Fill)
        .w(Sizing::FILL)
        .h(Sizing::FILL)
        .bg(Color::hex(0x000000).alpha(0.47))
        .items_center()
        .justify_center()
        .p(24.0)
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

/// Like [`overlay_panel`], but keeps `header` fixed above the scrolling body
/// (matching NSH modal_shell headers that never scroll away).
pub fn overlay_panel_with_header(
    ui: &mut Ui<'_>,
    pal: &Palette,
    max_w: f32,
    header: impl FnOnce(&mut Ui<'_>),
    content: impl FnOnce(&mut Ui<'_>),
) {
    let (ww, wh) = ui.window_size();
    let panel_w = max_w.min((ww - 48.0).max(240.0));
    let max_h = (wh * 0.88).min((wh - 64.0).max(200.0));
    ui.overlay(Place::Fill)
        .w(Sizing::FILL)
        .h(Sizing::FILL)
        .bg(Color::hex(0x000000).alpha(0.47))
        .items_center()
        .justify_center()
        .p(24.0)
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
                header(ui);
                ui.scroll()
                    .w(Sizing::FILL)
                    .max_h((max_h - 104.0).max(120.0))
                    .children(|ui| {
                        ui.column()
                            .w(Sizing::FILL)
                            .pr(10.0)
                            .gap(16.0)
                            .children(content);
                    });
            });
        });
}

/// Fixed-size centered modal for the advanced DNS/TUN dialog: the panel
/// takes the smaller of the requested max size and the window minus a
/// small margin on every side (520×596 on roomy windows, NSH
/// `NETWORK_DIALOG_WIDTH`/`HEIGHT`), the header and footer stay pinned,
/// and only the body scrolls.
pub fn overlay_panel_sized(
    ui: &mut Ui<'_>,
    pal: &Palette,
    max_w: f32,
    max_h: f32,
    header: impl FnOnce(&mut Ui<'_>),
    content: impl FnOnce(&mut Ui<'_>),
    footer: impl FnOnce(&mut Ui<'_>),
) {
    let (ww, wh) = ui.window_size();
    let panel_w = max_w.min((ww - 32.0).max(200.0));
    let panel_h = max_h.min((wh - 40.0).max(200.0));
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
                    .h(panel_h)
                    .max_h(panel_h)
                    .p(20.0)
                    .gap(12.0)
                    .rounded(tokens::CARD_RADIUS)
                    .bg(pal.surface)
                    .border(1.0, pal.edge)
                    .overflow_hidden(),
            )
            .children(|ui| {
                header(ui);
                ui.scroll().w(Sizing::FILL).fill().children(|ui| {
                    ui.column()
                        .w(Sizing::FILL)
                        .pr(10.0)
                        .gap(12.0)
                        .children(|ui| {
                            content(ui);
                        });
                });
                divider(ui, pal);
                footer(ui);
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
        card_title(ui, pal, title);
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

/// Compact anchored popup menu matching NSH's menu panel width and spacing
/// (unlike `cpui::Ui::dropdown_menu`, which has no public width cap).
pub fn compact_menu(
    ui: &mut Ui<'_>,
    pal: &Palette,
    anchor: &cpui::Response,
    width: f32,
    content: impl FnOnce(&mut Ui<'_>),
) {
    let place = Place::Anchored {
        anchor: anchor.rect(),
        side: cpui::Side::Bottom,
        align: cpui::Align::End,
    };
    ui.overlay_for(anchor, place)
        .w(width)
        .p(4.0)
        .gap(1.0)
        .rounded(tokens::SUBCARD_RADIUS)
        .bg(pal.surface)
        .border(1.0, pal.edge)
        .children(content);
}

/// One row inside [`compact_menu`]: 28px tall, subtle hover fill, optional
/// 14px SVG icon and danger tint for destructive actions.
#[allow(clippy::too_many_arguments)]
pub fn compact_menu_item(
    ui: &mut Ui<'_>,
    cache: &mut IconCache,
    pal: &Palette,
    key: &str,
    svg: &str,
    label: &str,
    enabled: bool,
    danger: bool,
) -> bool {
    let color = if !enabled {
        pal.muted
    } else if danger {
        pal.danger
    } else {
        pal.ink
    };
    let icon_color = if !enabled {
        pal.muted
    } else if danger {
        pal.danger
    } else {
        pal.muted
    };
    let bitmap = cache.bitmap(key, svg, 28, Some(icon_color));
    let mut clicked = false;
    let row = ui.container(
        Style::row()
            .w(Sizing::FILL)
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .rounded(tokens::CHIP_RADIUS),
    );
    let row = if enabled {
        hover_fill_look(row, pal)
    } else {
        row.opacity(tokens::DISABLED_OPACITY)
    };
    row.children(|ui| {
        if let Some(bitmap) = &bitmap {
            ui.image(bitmap).size(14.0, 14.0).alt(label.to_owned());
        }
        ui.text(label.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(color)
            .truncate();
        clicked = overlay_click(ui, label, enabled);
    });
    clicked
}

/// Hairline separator between sections inside [`compact_menu`].
pub fn compact_menu_separator(ui: &mut Ui<'_>, pal: &Palette) {
    ui.container(Style::column().w(Sizing::FILL).h(1.0).my(3.0).bg(pal.edge))
        .children(|_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_cache_rasterizes_once() {
        let mut cache = IconCache::default();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6" fill="#ff0000"/></svg>"##;
        let pixels = crate::ui_shared::raster::rasterize_svg("k", svg, 20, 20, None).unwrap();
        let first = cache.bitmap("k", svg, 20, None).expect("bitmap");
        // The renderer and Bitmap share one pixel allocation.
        assert!(std::sync::Arc::strong_count(&pixels.bytes) > 1);
        assert_eq!(first.size(), (20, 20));
        assert_eq!(cache.len(), 1);
        let second = cache.bitmap("k", svg, 20, None).expect("cached");
        assert_eq!(second.size(), (20, 20));
        assert_eq!(cache.len(), 1);
        assert!(cache.bitmap("k", svg, 20, Some(col(0x0000ff))).is_some());
        assert_eq!(cache.len(), 2);
        // The same key can describe a theme-dependent drawing. Replacing the
        // SVG must not silently reuse the previous pixels.
        let other = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6" fill="#0000ff"/></svg>"##;
        assert!(cache.bitmap("k", other, 20, None).is_some());
        assert_eq!(cache.len(), 2);
        assert_eq!(
            &cache
                .map
                .iter()
                .find(|(key, _)| key.0 == "k" && key.3 == [0, 0, 0, 255])
                .unwrap()
                .1
                .0,
            other
        );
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
