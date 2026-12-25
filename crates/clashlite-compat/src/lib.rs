//! Configuration compatibility screening, diff and redaction.
//!
//! Pure data-in/data-out helpers extracted from the main crate: `screen` enforces
//! client-side safety policy on a parsed configuration tree, `diff` compares two
//! trees without leaking secrets, and `redact` scrubs sensitive values. No
//! filesystem, process or network access happens here.

pub mod diff;
pub mod redact;
pub mod screen;
