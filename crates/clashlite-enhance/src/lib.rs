//! Configuration enhancement engine: merge / nodes / script extension items,
//! candidate preview in an isolated script worker, and authorized recompute.
//!
//! This crate is UI-, i18n- and host-free. Localized strings (such as the
//! published draft's display name) are supplied by the caller via
//! `default_name` parameters; timing/platform backstops for the worker are
//! the only OS-specific code and live in `runtime` behind target cfgs.

mod diff;
#[cfg(test)]
mod fixtures;
mod js;
mod merge;
mod model;
mod nodes;
pub mod pipeline;
pub mod runtime;

pub use clashlite_common::Draft;
pub use runtime::{
    dynamic_replace_preview, forget_source, handle, init, observe_source, precheck_all,
    publication, recompute_authorized, set_last_precheck, snapshot, source_meta,
    source_tree_digest, worker_available, worker_boot,
};
