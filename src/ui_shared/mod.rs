//! Frontend-shared layer declared by the desktop binary (`src/main.rs`)
//! only. The business library (`src/lib.rs`) never references it, which
//! keeps `--ui-layer-check` green. Both frontends (`ui`, `ui_cpui`) read
//! tokens, ids and rasterized assets from here so a change lands once.

/// Stable ids are the cross-frontend test contract; not every id is
/// referenced by production code yet.
#[cfg(feature = "ui-common")]
pub mod app_icons;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod custom;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod features;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod format;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod geo;
#[allow(dead_code)]
pub mod ids;
/// Motion tokens shared by both frontends (NSH keeps its own native
/// specs; CPUI reads these constants directly).
#[allow(dead_code)]
pub mod motion;
#[cfg(feature = "ui-common")]
pub mod network;
#[cfg(feature = "ui-common")]
pub mod raster;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod regions;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod settings;
/// Tokens are consumed by both frontends; a frontend not compiled into
/// this binary leaves some tones unused.
#[allow(dead_code)]
pub mod tokens;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod tray;
#[cfg(feature = "ui-common")]
#[allow(dead_code)]
pub mod update;
