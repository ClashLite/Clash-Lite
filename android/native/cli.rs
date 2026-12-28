// Retain Concord's mobile ABI alongside the upstream CLI entry points.
pub use concord::{concord_set_platform_host, concord_start};

/// # Safety
/// Only the sibling CLI calls this once, with main's argv excluding argv[0].
#[allow(unsafe_code, reason = "native launcher forwards argv for the duration of the call")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clashlite_concord_cli(
    count: std::ffi::c_int,
    arguments: *const *const std::ffi::c_char,
) -> std::ffi::c_int {
    if count < 1 || arguments.is_null() {
        return 1;
    }
    // SAFETY: main supplies exactly count non-null arguments, valid until it returns.
    let args = unsafe { std::slice::from_raw_parts(arguments, count as usize) };
    let mut input = Vec::new();
    for &arg in args {
        // SAFETY: the launcher passes NUL-terminated strings directly from argv.
        let Ok(value) = unsafe { std::ffi::CStr::from_ptr(arg) }.to_str() else {
            return 1;
        };
        input.push(value.to_owned());
    }
    if !matches!(input[0].as_str(), "-t" | "run" | "--version") {
        return 1;
    }
    i32::from(cli(input.into_iter()) != ExitCode::SUCCESS)
}
