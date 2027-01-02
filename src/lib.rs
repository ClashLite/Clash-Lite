//! Shared library with the core (non-UI) business logic for the Clash Lite
//! desktop and agent binaries.
//!
//! The desktop binary declares its `ui` module locally in `main.rs`, so
//! editing UI code does not force a rebuild of this library.

// Headless (agent) builds have no ui module consuming part of the shared
// tree; keep dead-code warnings enabled for the default (desktop) build.
#![cfg_attr(not(any(feature = "ui", feature = "ui-cpui")), allow(dead_code))]

/// Data directory suffix for `--dev-host` launches, compared against the
/// active data dir by the network and platform layers.
pub const DEV_DIR: &str = "app.clashlite.nsh.dev/core";

/// True only for binaries built by the official release workflow
/// (`CLASHLITE_OFFICIAL_RELEASE=1`). Local builds, `cargo dev`, and standalone
/// binaries default to `false` and display [`BUILD_TIME`] with a `dev` suffix.
pub const IS_RELEASE: bool = matches!(env!("CLASHLITE_IS_RELEASE").as_bytes(), b"1");
pub const BUILD_TIME: &str = env!("CLASHLITE_BUILD_TIME");
pub const DISPLAY_VERSION: &str = env!("CLASHLITE_DISPLAY_VERSION");
pub const CONCORD_VERSION: &str = env!("CONCORD_VERSION");

#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
pub(crate) mod agent_ipc;
pub mod backup;
pub mod bandwidth;
pub mod cli;
pub mod commands;
pub mod connections;
pub mod core;
pub mod delay_cache;
// Dead code on macOS test builds: the client half is only wired into
// `session` on Windows/Linux (macOS uses `mac_lite`), but the module is
// compiled under `cfg(test)` everywhere so its protocol tests run on any host.
#[cfg(any(windows, target_os = "linux", test))]
#[allow(dead_code)]
pub mod desktop_agent;
pub mod diagnose;
pub mod dns;
pub mod features;
pub mod geo;
pub mod i18n;
pub mod ipinfo;
pub mod legacy_store;
pub mod logs;
#[cfg(target_os = "macos")]
pub mod mac_agent_tray;
#[cfg(target_os = "macos")]
pub mod mac_lite;
pub mod network;
pub mod platform;
pub mod portable;
pub mod preferences;
pub mod probes;
pub mod proxy;
#[cfg(feature = "qr")]
pub mod qr;
pub mod regions;
pub mod routing;
pub mod service;
pub mod session;
pub mod smart;
pub mod subscriptions;
pub mod traffic;
pub mod updater;

// The allocation probe measures `session` (see `session::alloc_probe`), so
// gate the counting allocator the same way as the probe itself. Defining
// it in the library (rather than in either bin) keeps exactly one
// `#[global_allocator]` for the library unit-test binary and none for the
// shipped binaries, which link the library without `cfg(test)`.
#[cfg(test)]
#[global_allocator]
static ALLOC: session::alloc_probe::Counting = session::alloc_probe::Counting;
