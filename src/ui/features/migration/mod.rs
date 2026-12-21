//! Migration panel router: production uses `native` (backed directly by `backup::Bundle` + `Files`);
//! `legacy` is retained only for `experimental-workbenches` and legacy workbench tests.
#[cfg(any(test, not(feature = "experimental-workbenches")))]
mod native;
#[cfg(not(any(test, feature = "experimental-workbenches")))]
pub(crate) use native::panel;

#[cfg(any(test, feature = "experimental-workbenches"))]
mod legacy;
#[cfg(any(test, feature = "experimental-workbenches"))]
pub(crate) use legacy::panel;
