use windows_sys::Win32::System::SystemInformation::GetTickCount64;

/// Milliseconds since Windows started, shared across game callbacks and HUDs.
pub(crate) fn tick_ms() -> u64 {
    // SAFETY: GetTickCount64 takes no arguments and returns a scalar.
    unsafe { GetTickCount64() }
}
