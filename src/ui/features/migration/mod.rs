//! Migration panel over the native transaction (`backup::Bundle`, live `Files` and the
//! subscription catalog). The UI renders from the backend snapshot and sends intents.
pub(crate) use native::panel;
mod native;
