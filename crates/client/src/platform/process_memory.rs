use std::ffi::c_void;
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess,
};

/// Copies bytes from the current process. A failed or partial read returns
/// `None`, and callers discard the destination contents in that case.
pub(crate) fn copy_bytes(base: usize, offset: usize, output: &mut [u8]) -> Option<()> {
    if base == 0 {
        return None;
    }
    let addr = base.checked_add(offset)?;
    addr.checked_add(output.len())?;
    if output.is_empty() {
        return Some(());
    }
    let mut copied = 0;
    // SAFETY: Windows validates the source address. The destination slice and
    // the byte count output are owned and writable for the duration of the call.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            output.as_mut_ptr().cast(),
            output.len(),
            &mut copied,
        )
    };
    (ok != 0 && copied == output.len()).then_some(())
}

pub(crate) fn copy_array<const N: usize>(base: usize, offset: usize) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    copy_bytes(base, offset, &mut bytes)?;
    Some(bytes)
}
