//! CPUI theme built from `ui_shared::tokens`. Motion is hard-off
//! (`motion = 0`): every state change is instant, which is both the design
//! requirement and the idle-CPU story.

use crate::ui_shared::tokens;
use cpui::{Appearance, Color, FontSet, FontSpec, Theme};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub rail: Color,
    pub backdrop: Color,
    pub surface: Color,
    pub surface_alt: Color,
    pub control: Color,
    pub edge: Color,
    pub ink: Color,
    pub muted: Color,
    pub accent: Color,
    pub primary_fill: Color,
    pub upload_tint: Color,
    pub mint: Color,
    pub warn: Color,
    pub danger: Color,
    pub danger_fill: Color,
    pub hover_fill: Color,
    pub rail_hover: Color,
    pub selected_fill: Color,
    pub selected_edge: Color,
    pub on_primary: Color,
}

impl Palette {
    pub fn new(dark: bool, custom: Option<u32>) -> Self {
        let tone = |t: tokens::Tone| Color::hex(t.pick(dark));
        Self {
            dark,
            rail: tone(tokens::RAIL),
            backdrop: tone(tokens::BACKDROP),
            surface: tone(tokens::SURFACE),
            surface_alt: tone(tokens::SURFACE_ALT),
            control: tone(tokens::CONTROL),
            edge: tone(tokens::EDGE),
            ink: tone(tokens::INK),
            muted: tone(tokens::MUTED),
            accent: Color::hex(tokens::accent_rgb(dark, custom)),
            primary_fill: Color::hex(tokens::primary_fill_rgb(dark, custom)),
            upload_tint: tone(tokens::UPLOAD_TINT),
            mint: tone(tokens::MINT),
            warn: tone(tokens::WARN),
            danger: tone(tokens::DANGER),
            danger_fill: tone(tokens::DANGER_FILL),
            hover_fill: tone(tokens::HOVER_FILL),
            rail_hover: tone(tokens::RAIL_HOVER),
            selected_fill: Color::hex(tokens::selected_fill_rgb(dark, custom)),
            selected_edge: Color::hex(tokens::selected_edge_rgb(dark, custom)),
            on_primary: tone(tokens::ON_PRIMARY),
        }
    }

    /// Palette for the theme the framework currently shows.
    pub fn from_theme(theme: &Theme, custom: Option<u32>) -> Self {
        let mut palette = Self::new(theme.is_dark(), custom);
        // The framework theme already carries the accent; keep palette and
        // theme in lockstep for custom accents.
        palette.accent = theme.accent;
        palette.primary_fill = theme.accent;
        palette
    }

    pub fn to_theme(self) -> Theme {
        let base = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        Theme {
            background: self.backdrop,
            foreground: self.ink,
            surface: self.surface,
            muted: self.surface_alt,
            muted_foreground: self.muted,
            border: self.edge,
            border_strong: self.edge,
            accent: self.primary_fill,
            accent_hover: self.primary_fill,
            accent_active: self.primary_fill,
            accent_foreground: self.on_primary,
            secondary: self.control,
            secondary_foreground: self.ink,
            danger: self.danger_fill,
            danger_hover: Color::hex(tokens::DANGER_FILL_HOVER.pick(self.dark)),
            danger_active: self.danger_fill,
            success: self.mint,
            warning: self.warn,
            ring: self.primary_fill.alpha(0.35),
            selection: self.selected_fill,
            font_size: tokens::TEXT_BODY,
            font_size_sm: tokens::TEXT_SMALL,
            font_size_heading: tokens::TEXT_TITLE,
            font_size_title: tokens::TEXT_PAGE,
            radius_sm: tokens::CHIP_RADIUS,
            radius: tokens::CONTROL_RADIUS,
            radius_lg: tokens::CARD_RADIUS,
            control_height_sm: 26.0,
            control_height: tokens::BTN_H,
            control_height_lg: 36.0,
            row_height: 44.0,
            motion: 0.0,
            ..base
        }
    }
}

/// (light, dark) themes for `Options::themes`.
pub fn build_themes(custom: Option<u32>) -> (Theme, Theme) {
    (
        Palette::new(false, custom).to_theme(),
        Palette::new(true, custom).to_theme(),
    )
}

pub fn appearance(dark: Option<bool>) -> Appearance {
    match dark {
        Some(true) => Appearance::Dark,
        Some(false) => Appearance::Light,
        None => Appearance::System,
    }
}

/// System CJK UI font stack first, then the platform UI font, so CJK glyphs
/// use the same faces the native frontends use.
pub fn fonts() -> FontSet {
    let names: &[&str] = if cfg!(target_os = "macos") {
        &["PingFang SC", "SF Pro Text", "Helvetica Neue"]
    } else if cfg!(windows) {
        &["Microsoft YaHei UI", "Segoe UI"]
    } else {
        &["Noto Sans CJK SC", "Noto Sans", "Inter"]
    };
    let mono_names: &[&str] = if cfg!(target_os = "macos") {
        &["Menlo", "SF Mono"]
    } else if cfg!(windows) {
        &["Cascadia Mono", "Consolas"]
    } else {
        &["JetBrains Mono", "DejaVu Sans Mono"]
    };
    let mut fonts = FontSet::default();
    fonts.ui = names.iter().map(|n| FontSpec::Name((*n).into())).collect();
    fonts.mono = mono_names
        .iter()
        .map(|n| FontSpec::Name((*n).into()))
        .collect();
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_have_motion_off_and_shared_sizes() {
        let (light, dark) = build_themes(None);
        assert_eq!(light.motion, 0.0);
        assert_eq!(dark.motion, 0.0);
        assert_eq!(light.font_size, tokens::TEXT_BODY);
        assert_eq!(light.control_height, tokens::BTN_H);
        assert_eq!(light.radius_lg, tokens::CARD_RADIUS);
        assert!(!light.is_dark());
        assert!(dark.is_dark());
    }

    #[test]
    fn custom_accent_flows_to_both_themes() {
        let (light, dark) = build_themes(Some(0x00bcdf));
        assert_eq!(light.accent, Color::hex(0x00bcdf));
        // Theme accent carries the primary fill (button face), whose dark
        // variant blends only 8% toward white.
        assert_eq!(
            dark.accent,
            Color::hex(tokens::primary_fill_rgb(true, Some(0x00bcdf)))
        );
        let palette = Palette::from_theme(&light, Some(0x00bcdf));
        assert!(!palette.dark);
        assert_eq!(palette.mint, Color::hex(tokens::MINT.light));
    }
}
