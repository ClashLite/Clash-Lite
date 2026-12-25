//! Diagnostic construction helpers. Messages come from the host's locale
//! table (injected via [`set_translator`]); diagnostic payloads never carry
//! node objects, URLs with credentials, ports, keys or raw configuration text.

use clashlite_common::{Diagnostic, Severity};
use std::sync::Mutex;

/// Host-supplied translation: look up `message_key` and substitute `{name}`
/// placeholders. The host registers its locale lookup once at startup.
pub type Translate = fn(&str, &[(&str, String)]) -> String;

static TRANSLATOR: Mutex<Option<Translate>> = Mutex::new(None);

/// Register the host's diagnostic translator. Call once before use; without
/// one, messages fall back to the key plus any substituted argument values.
pub fn set_translator(translator: Translate) {
    *TRANSLATOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(translator);
}

fn translate(message_key: &str, args: &[(&str, String)]) -> String {
    if let Some(translator) = *TRANSLATOR.lock().unwrap_or_else(|e| e.into_inner()) {
        return translator(message_key, args);
    }
    let mut out = message_key.to_owned();
    let mut replaced = false;
    for (name, value) in args {
        let placeholder = format!("{{{name}}}");
        replaced |= out.contains(&placeholder);
        out = out.replace(&placeholder, value);
    }
    if replaced || args.is_empty() {
        out
    } else {
        let values: Vec<&str> = args.iter().map(|(_, value)| value.as_str()).collect();
        format!("{out}: {}", values.join(" "))
    }
}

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
        translate(message_key, args),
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
