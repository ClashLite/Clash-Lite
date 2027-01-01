//! Single source of truth for design tokens shared by the NSH (`ui`) and
//! CPUI (`ui_cpui`) frontends. Color values are `0xRRGGBB`; each tone keeps
//! its dark (night) and light (day) variant exactly as the NSH palette had
//! them, so both frontends render identical surfaces.

/// A color with a dark-mode and a light-mode value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    pub dark: u32,
    pub light: u32,
}

impl Tone {
    pub const fn new(dark: u32, light: u32) -> Self {
        Self { dark, light }
    }
    pub const fn fixed(rgb: u32) -> Self {
        Self {
            dark: rgb,
            light: rgb,
        }
    }
    pub const fn pick(self, dark: bool) -> u32 {
        if dark { self.dark } else { self.light }
    }
}

pub const RAIL: Tone = Tone::new(0x111214, 0xf3f4f6);
pub const BACKDROP: Tone = Tone::new(0x16171a, 0xf7f8fa);
pub const SURFACE: Tone = Tone::new(0x1d1f23, 0xffffff);
pub const SURFACE_ALT: Tone = Tone::new(0x25272c, 0xf1f2f5);
pub const CONTROL: Tone = Tone::new(0x141518, 0xf6f7f9);
pub const EDGE: Tone = Tone::new(0x2c2f36, 0xe4e6eb);
pub const INK: Tone = Tone::new(0xf2f3f5, 0x16181d);
pub const MUTED: Tone = Tone::new(0x989da8, 0x5c6270);
pub const UPLOAD_TINT: Tone = Tone::new(0x66c2e8, 0x0a789c);
pub const MINT: Tone = Tone::new(0x38c99b, 0x0e8363);
pub const WARN: Tone = Tone::new(0xeab348, 0xb06a00);
pub const DANGER: Tone = Tone::new(0xf06e6e, 0xc83741);
pub const HOVER_FILL: Tone = Tone::new(0x2a2d33, 0xeceef2);
pub const RAIL_HOVER: Tone = Tone::new(0x1f2126, 0xe8eaef);
pub const DANGER_SOFT: Tone = Tone::new(0x3a2a30, 0xfde8ea);
pub const WARN_SOFT: Tone = Tone::new(0x342f25, 0xfff7e5);
pub const INVERSE_FILL: Tone = Tone::new(0xf1f3f6, 0x2b3037);
pub const INVERSE_FILL_HOVER: Tone = Tone::new(0xe2e6ec, 0x414855);
pub const INVERSE_EDGE: Tone = Tone::new(0xdfe3e9, 0x242932);
pub const INVERSE_FG: Tone = Tone::new(0x181a20, 0xffffff);
pub const ON_PRIMARY: Tone = Tone::fixed(0xffffff);
/// NSH `toggle_track` off-state track fill and 1px edge (`tone` in
/// `src/ui/components.rs`): dark `0x3a3e44`/`0x4a4f57`, light `0xd4d9e0`/`0xc3c9d1`.
pub const TOGGLE_TRACK_OFF: Tone = Tone::new(0x3a3e44, 0xd4d9e0);
pub const TOGGLE_TRACK_OFF_EDGE: Tone = Tone::new(0x4a4f57, 0xc3c9d1);
/// NSH thumb grip bars and the off-state `○` ring (`tone(0xadb4be, 0xbbc1c9)` /
/// fixed `0x8b94a1` in `toggle_track`).
pub const TOGGLE_GRIP: Tone = Tone::new(0xadb4be, 0xbbc1c9);
pub const TOGGLE_RING: Tone = Tone::fixed(0x8b94a1);
pub const DANGER_FILL: Tone = Tone::fixed(0xc73742);
pub const DANGER_FILL_HOVER: Tone = Tone::fixed(0xab2432);

/// Default (no custom accent) accent text/fill tones.
pub const ACCENT_DEFAULT: Tone = Tone::new(0x53a6ff, 0x146cd6);
pub const PRIMARY_FILL_DEFAULT: Tone = Tone::new(0x1f87f5, 0x1677e6);
/// NSH `primary_action` hover fill (`tone(0x3695f8, 0x1266c7)` in
/// `src/ui/components.rs`); the pressed state darkens it a further step.
pub const PRIMARY_FILL_HOVER_DEFAULT: Tone = Tone::new(0x3695f8, 0x1266c7);
pub const SELECTED_FILL_DEFAULT: Tone = Tone::new(0x1d2b3d, 0xeaf3ff);
pub const SELECTED_EDGE_DEFAULT: Tone = Tone::new(0x2d4b73, 0xbad7fc);

/// Linear blend of two `0xRRGGBB` colors; `weight` 0 keeps `base`, 1 takes `target`.
pub fn blend_rgb(base: u32, target: u32, weight: f32) -> u32 {
    let w = weight.clamp(0.0, 1.0);
    let mix = |a: u32, b: u32| -> u32 { ((a as f32) * (1.0 - w) + (b as f32) * w).round() as u32 };
    let r = mix((base >> 16) & 0xff, (target >> 16) & 0xff);
    let g = mix((base >> 8) & 0xff, (target >> 8) & 0xff);
    let b = mix(base & 0xff, target & 0xff);
    (r << 16) | (g << 8) | b
}

/// Accent color for a custom accent (`None` = built-in blue), per palette.
pub fn accent_rgb(dark: bool, custom: Option<u32>) -> u32 {
    match custom {
        Some(rgb) => {
            if dark {
                blend_rgb(rgb, 0xffffff, 0.22)
            } else {
                rgb & 0x00ff_ffff
            }
        }
        None => ACCENT_DEFAULT.pick(dark),
    }
}

pub fn primary_fill_rgb(dark: bool, custom: Option<u32>) -> u32 {
    match custom {
        Some(rgb) => {
            if dark {
                blend_rgb(rgb, 0xffffff, 0.08)
            } else {
                rgb & 0x00ff_ffff
            }
        }
        None => PRIMARY_FILL_DEFAULT.pick(dark),
    }
}

/// Hover fill of a primary button: the fixed NSH tone for the default
/// accent; for a custom accent, lifted toward white on dark (mirroring
/// [`accent_rgb`]) and darkened on light.
pub fn primary_hover_rgb(dark: bool, custom: Option<u32>) -> u32 {
    match custom {
        Some(rgb) => {
            let rgb = rgb & 0x00ff_ffff;
            if dark {
                blend_rgb(rgb, 0xffffff, 0.22)
            } else {
                blend_rgb(rgb, 0x000000, 0.10)
            }
        }
        None => PRIMARY_FILL_HOVER_DEFAULT.pick(dark),
    }
}

/// Pressed fill of a primary button: one step darker than its hover fill
/// (NSH presses by opacity; the CPUI button widget takes a solid color).
pub fn primary_active_rgb(dark: bool, custom: Option<u32>) -> u32 {
    blend_rgb(primary_hover_rgb(dark, custom), 0x000000, 0.08)
}

/// Pressed fill of a danger button, one step darker than its hover fill.
pub fn danger_active_rgb() -> u32 {
    blend_rgb(DANGER_FILL_HOVER.dark, 0x000000, 0.08)
}

pub fn selected_fill_rgb(dark: bool, custom: Option<u32>) -> u32 {
    match custom {
        Some(rgb) => {
            if dark {
                blend_rgb(SURFACE.dark, rgb, 0.16)
            } else {
                blend_rgb(SURFACE.light, rgb, 0.10)
            }
        }
        None => SELECTED_FILL_DEFAULT.pick(dark),
    }
}

pub fn selected_edge_rgb(dark: bool, custom: Option<u32>) -> u32 {
    match custom {
        Some(rgb) => {
            if dark {
                blend_rgb(SURFACE.dark, rgb, 0.36)
            } else {
                blend_rgb(SURFACE.light, rgb, 0.30)
            }
        }
        None => SELECTED_EDGE_DEFAULT.pick(dark),
    }
}

// Type scale. Five steps tuned for compact desktop hierarchy.
pub const TEXT_CAPTION: f32 = 11.5;
pub const TEXT_SMALL: f32 = 12.5;
pub const TEXT_BODY: f32 = 13.5;
pub const TEXT_TITLE: f32 = 15.0;
pub const TEXT_PAGE: f32 = 20.0;

// Radius gradient.
pub const CHIP_RADIUS: f32 = 6.0;
pub const CONTROL_RADIUS: f32 = 8.0;
pub const SUBCARD_RADIUS: f32 = 10.0;
pub const CARD_RADIUS: f32 = 12.0;
pub const PILL_RADIUS: f32 = 999.0;

// Control metrics.
pub const BTN_H: f32 = 32.0;
/// Fixed NSH settings-row dropdown width (`.w(px(160.))`), so a column of
/// dropdowns aligns instead of shrinking to the selected label.
pub const DROPDOWN_WIDTH: f32 = 160.0;
pub const DISABLED_OPACITY: f32 = 0.5;
pub const PRESSED_OPACITY: f32 = 0.82;

// Window geometry and responsive breakpoints.
pub const MIN_WINDOW_WIDTH: f32 = 740.0;
pub const MIN_WINDOW_HEIGHT: f32 = 520.0;
pub const TITLE_BAR_HEIGHT: f32 = 40.0;
pub const SIDEBAR_WIDTH: f32 = 176.0;
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 66.0;
/// Below this window width the sidebar folds to icons.
pub const NARROW_WINDOW: f32 = 860.0;
pub const CONTENT_MAX_WIDTH: f32 = 1160.0;
pub const SETTINGS_MAX_W: f32 = 750.0;

/// Maximum logical size of the advanced DNS/TUN dialog.
pub const NETWORK_DIALOG_WIDTH: f32 = 520.0;
pub const NETWORK_DIALOG_HEIGHT: f32 = 596.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_endpoints_and_midpoint() {
        assert_eq!(blend_rgb(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(blend_rgb(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(blend_rgb(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(blend_rgb(0x123456, 0xffffff, 2.0), 0xffffff);
    }

    #[test]
    fn accent_defaults_match_shared_tones() {
        assert_eq!(accent_rgb(false, None), 0x146cd6);
        assert_eq!(accent_rgb(true, None), 0x53a6ff);
        assert_eq!(primary_fill_rgb(false, None), 0x1677e6);
        assert_eq!(accent_rgb(false, Some(0x00bcdf)), 0x00bcdf);
        assert_eq!(selected_fill_rgb(false, None), SELECTED_FILL_DEFAULT.light);
    }

    #[test]
    fn geometry_is_ordered() {
        const {
            assert!(SIDEBAR_COLLAPSED_WIDTH < SIDEBAR_WIDTH);
            assert!(MIN_WINDOW_WIDTH < NARROW_WINDOW);
            assert!(CONTENT_MAX_WIDTH > SETTINGS_MAX_W);
        }
    }
}
