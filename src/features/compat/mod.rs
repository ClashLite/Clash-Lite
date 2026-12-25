//! Configuration check: a machine-readable capability table, bounded YAML parsing,
//! policy screening, diff and redaction. `check` is the stateless entry point the
//! service and onboarding use; nothing here is stored or applied.
pub mod check;
pub(crate) use clashlite_compat::screen;
pub use clashlite_compat::{diff, redact};
#[cfg(test)]
mod tests;
pub mod yaml;
