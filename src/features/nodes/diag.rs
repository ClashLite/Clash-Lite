//! Diagnostic construction helpers. Messages come from the module's bilingual
//! locale files; diagnostic payloads never carry node objects, URLs with
//! credentials, ports, keys or raw configuration text.

use crate::features::common::{Diagnostic, Severity};

use super::i18n;

pub(crate) fn dx(
    code: &str,
    path: impl AsRef<str>,
    severity: Severity,
    message_key: &str,
    args: &[(&str, String)],
) -> Diagnostic {
    let mut diag = Diagnostic::new(
        code.to_owned(),
        path.as_ref().to_owned(),
        severity,
        i18n::text_args(message_key, args),
    );
    diag.needs_user = matches!(severity, Severity::Error | Severity::Blocking);
    diag
}

pub(crate) fn info(
    code: &str,
    path: impl AsRef<str>,
    message_key: &str,
    args: &[(&str, String)],
) -> Diagnostic {
    dx(code, path.as_ref(), Severity::Info, message_key, args)
}

pub(crate) fn warning(
    code: &str,
    path: impl AsRef<str>,
    message_key: &str,
    args: &[(&str, String)],
) -> Diagnostic {
    dx(code, path.as_ref(), Severity::Warning, message_key, args)
}

pub(crate) fn error(
    code: &str,
    path: impl AsRef<str>,
    message_key: &str,
    args: &[(&str, String)],
) -> Diagnostic {
    let mut d = dx(code, path.as_ref(), Severity::Error, message_key, args);
    d.needs_user = true;
    d
}

pub(crate) fn blocking(
    code: &str,
    path: impl AsRef<str>,
    message_key: &str,
    args: &[(&str, String)],
) -> Diagnostic {
    let mut d = dx(code, path.as_ref(), Severity::Blocking, message_key, args);
    d.needs_user = true;
    d
}

pub(crate) fn has_blocking(diags: &[Diagnostic]) -> bool {
    diags
        .iter()
        .any(|d| matches!(d.severity, Severity::Error | Severity::Blocking))
}
