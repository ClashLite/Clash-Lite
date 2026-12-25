//! Thin adapter over the `clashlite-js` crate: maps its diagnostics back to
//! the enhance module's [`Issue`] type so existing callers are unchanged.

use std::time::Instant;

use serde_json::Value as JsonValue;

use super::model::{Issue, issue_code};

pub(crate) use clashlite_js::{ExecOutput, JsError};

const _: () = assert!(super::model::MAX_SCRIPT_BYTES == clashlite_js::MAX_SCRIPT_BYTES);

/// Validates script syntax without executing it. The definition is expected to
/// be { format: 1, source: string }; runtime budgets live in the run payload.
pub(crate) fn validate_definition(definition: &JsonValue, format_version: u32) -> Vec<Issue> {
    clashlite_js::validate_definition(definition, format_version)
        .into_iter()
        .map(|issue| {
            Issue::new(issue_code(&issue.code), issue.path, issue.message).with_line(issue.line)
        })
        .collect()
}

/// Runs main(config) in the current process. Callers must run this only in a
/// dedicated worker process with OS limits; the interpreter itself is not a
/// sandbox boundary.
pub(crate) fn execute(
    source: &str,
    config: &JsonValue,
    deadline: Instant,
    heap_bytes: usize,
    output_bytes: usize,
) -> Result<ExecOutput, JsError> {
    clashlite_js::execute(source, config, deadline, heap_bytes, output_bytes)
}
