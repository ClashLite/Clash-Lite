//! Restricted YAML front-end for compatibility screening.
//!
//! The implementation lives in the `clashlite-yaml` crate; this module only
//! re-exports it at crate visibility so existing callers are unchanged.

pub(crate) use clashlite_yaml::*;
