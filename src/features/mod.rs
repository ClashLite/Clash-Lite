//! Feature editors stage changes. The service alone publishes them to the live catalog.
#[derive(Clone)]
pub(crate) struct Draft {
    pub key: String,
    pub name: String,
    pub yaml: String,
    pub digest: String,
}
pub(crate) mod common;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) mod compat;
pub(crate) mod enhance;
pub(crate) mod migration;
pub(crate) mod network;
pub(crate) mod nodes;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) mod onboarding;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) mod profiles;

#[cfg(any(test, feature = "experimental-workbenches"))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(test, feature = "experimental-workbenches"))]
static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);
#[cfg(any(test, feature = "experimental-workbenches"))]
static ONBOARDING_NAVIGATE: AtomicBool = AtomicBool::new(false);

/// Called before the service starts. The silent value is applied when onboarding loads.
pub(crate) fn set_window_open(open: bool) {
    #[cfg(any(test, feature = "experimental-workbenches"))]
    WINDOW_OPEN.store(open, Ordering::Release);
    #[cfg(not(any(test, feature = "experimental-workbenches")))]
    let _ = open;
}

/// Consumes one backend presentation request for a visible window. An open launch already
/// initialized onboarding on the service thread; only a silent launch first becomes visible
/// here, so initialization is raced no more than the actual open event.
pub(crate) fn window_presented() -> bool {
    #[cfg(any(test, feature = "experimental-workbenches"))]
    {
        if !WINDOW_OPEN.swap(true, Ordering::AcqRel) {
            onboarding::init_for_startup(&crate::session::data_dir(), true);
            let fresh = onboarding::snapshot()
                .get("auto_present")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let pending = ONBOARDING_NAVIGATE.swap(false, Ordering::AcqRel);
            return (pending || fresh) && onboarding::has_other_client_files();
        }
        ONBOARDING_NAVIGATE.swap(false, Ordering::AcqRel) && onboarding::has_other_client_files()
    }
    #[cfg(not(any(test, feature = "experimental-workbenches")))]
    {
        false
    }
}

pub(crate) fn other_clients_detected() -> bool {
    #[cfg(any(test, feature = "experimental-workbenches"))]
    {
        onboarding::has_other_client_files()
    }
    #[cfg(not(any(test, feature = "experimental-workbenches")))]
    {
        false
    }
}

pub(crate) fn init(dir: &std::path::Path) {
    nodes::init(dir);
    #[cfg(any(test, feature = "experimental-workbenches"))]
    profiles::init(dir);
    #[cfg(any(test, feature = "experimental-workbenches"))]
    compat::init(dir);
    enhance::init(dir);
    network::init(dir);
    migration::init(dir);
    #[cfg(any(test, feature = "experimental-workbenches"))]
    {
        let open = WINDOW_OPEN.load(Ordering::Acquire);
        if open {
            onboarding::init(dir);
        } else {
            onboarding::init_for_startup(dir, false);
        }
        if open
            && onboarding::snapshot()
                .get("auto_present")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
        {
            ONBOARDING_NAVIGATE.store(true, Ordering::Release);
        }
    }
}

/// Called on the single service thread. A module owns its validation and persists its snapshot before replying.
pub(crate) fn dispatch(command: common::FeatureCommand) {
    let reply = match command.module.as_str() {
        "nodes" => nodes::handle(command),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        "profiles" => profiles::handle(command),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        "compat" => compat::handle(command),
        "enhance" => enhance::handle(command),
        "network" => network::handle(command),
        "migration" => migration::handle(command),
        #[cfg(any(test, feature = "experimental-workbenches"))]
        "onboarding" => onboarding::handle(command),
        _ => common::FeatureReply::error(
            command.envelope,
            "unknown",
            "unknown_module",
            "Unknown feature module.",
        ),
    };
    common::remember_reply(reply);
    crate::session::poke();
}
