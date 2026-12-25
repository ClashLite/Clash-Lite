//! Shared library for the Clash Lite desktop and agent binaries.
//!
//! Both binaries declare their internal modules here once, so the module
//! tree (and its unit tests) compile a single time instead of once per bin.

// Headless (agent) builds have no ui module consuming part of the shared
// tree; the ui build keeps dead-code warnings enabled.
#![cfg_attr(not(feature = "ui"), allow(dead_code))]

/// Data directory suffix for `--dev-host` launches, compared against the
/// active data dir by the network and platform layers.
pub const DEV_DIR: &str = "app.clashlite.nsh.dev/core";

pub mod backup;
pub mod bandwidth;
pub mod cli;
pub mod commands;
pub mod connections;
pub mod core;
pub mod delay_cache;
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
pub mod preferences;
pub mod proxy;
#[cfg(feature = "ui")]
pub mod qr;
pub mod regions;
pub mod routing;
pub mod service;
pub mod session;
pub mod smart;
pub mod subscriptions;
pub mod traffic;
#[cfg(feature = "ui")]
pub mod ui;
pub mod updater;

// The allocation probe only exists for UI test builds (see `session`), so
// gate the counting allocator the same way. Defining it in the library
// (rather than in either bin) keeps exactly one `#[global_allocator]` for
// the unit-test binary and none for the shipped binaries.
#[cfg(all(test, feature = "ui"))]
#[global_allocator]
static ALLOC: session::alloc_probe::Counting = session::alloc_probe::Counting;
