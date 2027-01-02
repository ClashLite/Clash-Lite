//! Custom-node and group editor engine: stable identity, groups, selection,
//! delay probes and local edits. This crate is UI-, i18n- and OS-free; the
//! host injects diagnostic translation via [`diag::set_translator`] and the
//! publication label via `Runtime::publication`.

pub mod compose;
pub mod diag;
pub mod group;
pub mod identity;
pub mod localnode;
pub mod model;
pub mod pool;
pub mod regexlite;
pub mod regions;
pub mod runtime;
mod source_refs;

pub use diag::set_translator;
pub use runtime::Runtime;
