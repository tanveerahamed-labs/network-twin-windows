//! Ctrl+C only requests cancellation. The coordinator owns the journal and
//! terminal decision. No disk access, allocation or format work in the handler.
use std::sync::atomic::AtomicBool;
static REQUESTED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
unsafe extern "system" fn on_control(code: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if code == CTRL_C_EVENT || code == CTRL_BREAK_EVENT {
        REQUESTED.store(true, std::sync::atomic::Ordering::Release);
        1
    } else {
        0
    }
}
pub fn cli_cancel() -> anyhow::Result<&'static AtomicBool> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{GetConsoleCP, SetConsoleCtrlHandler};
        // SAFETY: the callback has process lifetime and a matching ABI. It
        // touches only the static atomic. A detached CLI has no console.
        if unsafe { GetConsoleCP() } != 0
            && unsafe { SetConsoleCtrlHandler(Some(on_control), 1) } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(&REQUESTED)
}
