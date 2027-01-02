//! CPUI theme built from `ui_shared::tokens` and `ui_shared::motion`.
//! Live themes run with `motion = motion::MOTION_TAP_SECS` (0.12s, matching
//! `cpui`'s default and NSH `MOTION_TAP`) so hover fades and overlays stay
//! snappy instead of taking 1.0s; `to_theme_static` keeps `motion = 0.0` for
//! deterministic preview screenshots and tests.

use crate::ui_shared::motion;
use crate::ui_shared::tokens;
use cpui::{
    Appearance, Color, FontSet, FontSpec, FontWeight, GenericFamily, Motion, Spring, Theme,
};

/// Font weights tuned per platform UI font, mirroring NSH `weight_bold`
/// (`src/ui/components.rs`): macOS and Windows use the original weights;
/// Linux steps down one notch.
pub const fn weight_bold() -> FontWeight {
    if cfg!(any(target_os = "macos", windows)) {
        FontWeight::BOLD
    } else {
        FontWeight::SEMIBOLD
    }
}

pub const fn weight_semibold() -> FontWeight {
    if cfg!(any(target_os = "macos", windows)) {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::MEDIUM
    }
}

pub const fn weight_medium() -> FontWeight {
    if cfg!(any(target_os = "macos", windows)) {
        FontWeight::MEDIUM
    } else {
        FontWeight::NORMAL
    }
}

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
    pub accent_hover: Color,
    pub accent_active: Color,
    pub danger_hover: Color,
    pub danger_active: Color,
    pub inverse_fill: Color,
    pub inverse_fill_hover: Color,
    pub inverse_edge: Color,
    pub inverse_fg: Color,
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
    /// NSH `toggle_track` off-state pieces (see `ui_shared::tokens`).
    pub toggle_off_track: Color,
    pub toggle_off_edge: Color,
    pub toggle_grip: Color,
    pub toggle_ring: Color,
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
            accent_hover: Color::hex(tokens::primary_hover_rgb(dark, custom)),
            accent_active: Color::hex(tokens::primary_active_rgb(dark, custom)),
            danger_hover: Color::hex(tokens::DANGER_FILL_HOVER.pick(dark)),
            danger_active: Color::hex(tokens::danger_active_rgb()),
            inverse_fill: tone(tokens::INVERSE_FILL),
            inverse_fill_hover: tone(tokens::INVERSE_FILL_HOVER),
            inverse_edge: tone(tokens::INVERSE_EDGE),
            inverse_fg: tone(tokens::INVERSE_FG),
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
            toggle_off_track: tone(tokens::TOGGLE_TRACK_OFF),
            toggle_off_edge: tone(tokens::TOGGLE_TRACK_OFF_EDGE),
            toggle_grip: tone(tokens::TOGGLE_GRIP),
            toggle_ring: tone(tokens::TOGGLE_RING),
        }
    }

    /// Palette for the theme the framework currently shows.
    pub fn from_theme(theme: &Theme, custom: Option<u32>) -> Self {
        let mut palette = Self::new(theme.is_dark(), custom);
        // The framework theme already carries the accent; keep palette and
        // theme in lockstep for custom accents.
        palette.accent = theme.accent;
        palette.primary_fill = theme.accent;
        palette.accent_hover = theme.accent_hover;
        palette.accent_active = theme.accent_active;
        palette
    }

    /// Live theme: motion enabled at `MOTION_TAP_SECS` (0.12s, matching
    /// `cpui`'s default and NSH `MOTION_TAP`). `theme.motion` is measured in
    /// seconds, so `1.0` made overlays and hover fades crawl for a full second.
    pub fn to_theme(self) -> Theme {
        self.to_theme_with_motion(motion::MOTION_TAP_SECS)
    }

    /// Static theme: motion hard-off (`motion = 0.0`), so every animated
    /// value snaps to its final state in the current frame. Used by the
    /// offscreen `--preview` renderer for deterministic screenshots.
    // Only called from the `ui-preview`-gated preview module (and tests).
    #[allow(dead_code)]
    pub fn to_theme_static(self) -> Theme {
        self.to_theme_with_motion(0.0)
    }

    fn to_theme_with_motion(self, motion: f32) -> Theme {
        let base = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        Theme {
            background: self.backdrop,
            foreground: self.ink,
            surface: self.surface,
            // CPUI paints `muted` as the hover fill of outline/ghost
            // buttons, menus and list items; NSH's hover fill is exactly
            // `hover_fill`, so route it there (not the `surface_alt` fill).
            muted: self.hover_fill,
            muted_foreground: self.muted,
            border: self.edge,
            border_strong: self.edge,
            accent: self.primary_fill,
            accent_hover: self.accent_hover,
            accent_active: self.accent_active,
            accent_foreground: self.on_primary,
            secondary: self.control,
            secondary_foreground: self.ink,
            danger: self.danger_fill,
            danger_hover: self.danger_hover,
            danger_active: self.danger_active,
            danger_foreground: self.on_primary,
            scrim: Color::hex(0x000000).alpha(0.47),
            tooltip: self.surface_alt,
            tooltip_foreground: self.ink,
            disabled_opacity: tokens::DISABLED_OPACITY,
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
            motion,
            ..base
        }
    }
}

/// NSH-aligned pill spring (`pill_spring` in `src/ui/motion.rs`): stiffness
/// 900 / mass 1 / damping 40 expressed as frequency 30 rad/s at damping
/// ratio ≈0.67 — snappy with a single ~6% overshoot, for toggle thumbs
/// and sliding segmented pills.
pub fn pill_spring() -> Spring {
    Spring::critically_damped()
        .frequency(motion::PILL_SPRING_FREQUENCY)
        .damping(motion::PILL_SPRING_DAMPING)
}

/// Ease-out-expo transition over `secs` (NSH `EASE_OUT_EXPO`).
pub fn ease_out_expo(secs: f32) -> Motion {
    let (x1, y1, x2, y2) = motion::EASE_OUT_EXPO;
    Motion::new(secs).cubic_bezier(x1, y1, x2, y2)
}

/// Sidebar collapse/expand transition (NSH `SIDEBAR_EASING` over the
/// 320ms panel duration).
pub fn sidebar_motion() -> Motion {
    let (x1, y1, x2, y2) = motion::SIDEBAR_EASING;
    Motion::new(motion::MOTION_PANEL_SECS).cubic_bezier(x1, y1, x2, y2)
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

/// UI font stack mirroring NSH `ui_font_stack` (`src/ui/shell.rs`): on macOS
/// the native system font first (`system-ui` = SF Pro Text for Latin, with
/// crisp Medium/SemiBold/Bold faces) and PingFang SC only as the CJK
/// fallback — putting PingFang first flattened every weight to its Regular
/// face. Other platforms keep their CJK-first system stacks.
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
    if cfg!(target_os = "macos") {
        // `system-ui, PingFang SC`: SF Pro Text fronts Latin (its weight
        // faces render Medium/SemiBold/Bold crisply); PingFang SC fills CJK.
        fonts.ui = vec![
            FontSpec::Generic(GenericFamily::SystemUi),
            FontSpec::Name("PingFang SC".into()),
            FontSpec::Name("SF Pro Text".into()),
        ];
    }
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
    fn themes_have_motion_on_and_shared_sizes() {
        let (light, dark) = build_themes(None);
        assert_eq!(light.motion, motion::MOTION_TAP_SECS);
        assert_eq!(dark.motion, motion::MOTION_TAP_SECS);
        // Static variant (preview screenshots) snaps instantly.
        assert_eq!(
            Palette::new(false, None).to_theme().motion,
            motion::MOTION_TAP_SECS
        );
        assert_eq!(Palette::new(false, None).to_theme_static().motion, 0.0);
        assert_eq!(Palette::new(true, None).to_theme_static().motion, 0.0);
        // Motion helpers carry the shared NSH tokens.
        let spring = pill_spring();
        assert_eq!(spring.frequency, motion::PILL_SPRING_FREQUENCY);
        assert_eq!(spring.damping, motion::PILL_SPRING_DAMPING);
        assert_eq!(ease_out_expo(0.25).seconds, 0.25);
        assert_eq!(
            ease_out_expo(0.25).easing,
            cpui::Easing::CubicBezier(
                motion::EASE_OUT_EXPO.0,
                motion::EASE_OUT_EXPO.1,
                motion::EASE_OUT_EXPO.2,
                motion::EASE_OUT_EXPO.3
            )
        );
        assert_eq!(sidebar_motion().seconds, motion::MOTION_PANEL_SECS);
        assert_eq!(light.font_size, tokens::TEXT_BODY);
        assert_eq!(light.control_height, tokens::BTN_H);
        assert_eq!(light.radius_lg, tokens::CARD_RADIUS);
        assert!(!light.is_dark());
        assert!(dark.is_dark());
    }

    #[test]
    fn weights_match_nsh_platform_steps() {
        // macOS/Windows keep the original NSH weights; Linux steps down one.
        if cfg!(any(target_os = "macos", windows)) {
            assert_eq!(weight_bold(), FontWeight::BOLD);
            assert_eq!(weight_semibold(), FontWeight::SEMIBOLD);
            assert_eq!(weight_medium(), FontWeight::MEDIUM);
        } else {
            assert_eq!(weight_bold(), FontWeight::SEMIBOLD);
            assert_eq!(weight_semibold(), FontWeight::MEDIUM);
            assert_eq!(weight_medium(), FontWeight::NORMAL);
        }
        // Toggle off-track tones are the NSH `toggle_track` values.
        let light = Palette::new(false, None);
        assert_eq!(light.toggle_off_track, Color::hex(0xd4d9e0));
        assert_eq!(light.toggle_off_edge, Color::hex(0xc3c9d1));
        let dark = Palette::new(true, None);
        assert_eq!(dark.toggle_off_track, Color::hex(0x3a3e44));
        assert_eq!(dark.toggle_off_edge, Color::hex(0x4a4f57));
        assert_eq!(dark.toggle_ring, Color::hex(0x8b94a1));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_fonts_front_system_ui_then_pingfang() {
        // NSH `ui_font_stack`: "system-ui, PingFang SC" — SF Pro Text fronts
        // Latin so Medium/SemiBold/Bold faces stay crisp.
        let fonts = fonts();
        assert_eq!(fonts.ui[0], FontSpec::Generic(GenericFamily::SystemUi));
        assert_eq!(fonts.ui[1], FontSpec::Name("PingFang SC".into()));
    }

    #[test]
    fn button_hover_colors_match_nsh() {
        let (light, dark) = build_themes(None);
        // NSH primary_action hover: tone(0x3695f8 dark, 0x1266c7 light).
        assert_eq!(light.accent_hover, Color::hex(0x1266c7));
        assert_eq!(dark.accent_hover, Color::hex(0x3695f8));
        assert_ne!(light.accent_active, light.accent_hover);
        assert_ne!(dark.accent_active, dark.accent_hover);
        // Outline/ghost hover paints `muted`; NSH hovers with hover_fill.
        assert_eq!(light.muted, Color::hex(tokens::HOVER_FILL.light));
        assert_eq!(dark.muted, Color::hex(tokens::HOVER_FILL.dark));
        // Danger hover is the fixed NSH tone in both palettes.
        assert_eq!(light.danger_hover, Color::hex(0xab2432));
        assert_eq!(dark.danger_hover, Color::hex(0xab2432));
        assert_eq!(light.danger, Color::hex(0xc73742));
        assert_eq!(light.danger_foreground, Color::hex(0xffffff));
        assert_eq!(dark.danger_foreground, Color::hex(0xffffff));
        assert_eq!(light.disabled_opacity, tokens::DISABLED_OPACITY);
        // Custom accent: hover lifts/darkens the custom fill, active steps down.
        let (clight, cdark) = build_themes(Some(0x00bcdf));
        assert_eq!(
            clight.accent_hover,
            Color::hex(tokens::primary_hover_rgb(false, Some(0x00bcdf)))
        );
        assert_eq!(
            cdark.accent_active,
            Color::hex(tokens::primary_active_rgb(true, Some(0x00bcdf)))
        );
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
