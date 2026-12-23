//! Configuration check: a machine-readable capability table, bounded YAML parsing,
//! policy screening, diff and redaction. `check` is the stateless entry point the
//! service and onboarding use; nothing here is stored or applied.
pub(crate) mod check;
pub(crate) mod diff;
pub(crate) mod redact;
mod screen;
#[cfg(test)]
mod tests;
pub(crate) mod yaml;
