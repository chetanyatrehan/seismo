//! One Seismo per user session. Opening Seismo while it already runs (for example in the
//! notification area) shows the running window instead of starting a second recorder.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowExW, FindWindowW, GetWindowThreadProcessId,
    IsIconic, PostMessageW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, PCWSTR};

use crate::tray::{WINDOW_CLASS, WM_QUIT_REQUEST, WM_SHOW_REQUEST};

/// Held for as long as this is the running Seismo. Dropping it lets another start.
pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the mutex handle came from CreateMutexW and is closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Claims the session's Seismo mutex named `name`. `None` if another Seismo holds it.
/// "Local\" names are per sign-in session, so two users on one PC each get their own.
pub fn claim(name: &str) -> Option<Instance> {
    let name = HSTRING::from(format!(r"Local\{name}"));
    // SAFETY: creates or opens a named mutex; the name lives until the call returns.
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.ok()?;
    // SAFETY: reads this thread's last error, set by CreateMutexW just above.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if existed {
        // SAFETY: the handle was opened above and is not used after this.
        let _ = unsafe { CloseHandle(handle) };
        return None;
    }
    Some(Instance(handle))
}

/// Asks the running Seismo to show its window. Returns `false` if it could not be found
/// (it may still be starting).
pub fn wake_running() -> bool {
    // SAFETY: looks up a top-level window by its class name, a static wide string.
    let Ok(hwnd) = (unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) }) else {
        return false;
    };
    // Let the running Seismo bring its window to the front; Windows only allows that to the
    // process the user last used, which is this one.
    // SAFETY: takes a plain value.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    // SAFETY: posts a message to the window found above.
    unsafe { PostMessageW(Some(hwnd), WM_SHOW_REQUEST, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Asks the running Seismo to quit, as "Quit Seismo" in its icon's menu does. Returns
/// `false` if it could not be found (it may still be starting).
pub fn ask_to_quit() -> bool {
    // SAFETY: looks up a top-level window by its class name, a static wide string.
    let Ok(hwnd) = (unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) }) else {
        return false;
    };
    // SAFETY: posts a message to the window found above.
    unsafe { PostMessageW(Some(hwnd), WM_QUIT_REQUEST, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Brings this process's top-level window titled `title` to the front, restoring it if it
/// is minimized.
pub fn bring_to_front(title: &str) {
    let title = HSTRING::from(title);
    let me = std::process::id();
    let mut after: Option<HWND> = None;
    // At most a few windows share a title; the bound guards against an endless loop.
    for _ in 0..64 {
        // SAFETY: finds the next top-level window with this title after `after`.
        let found = unsafe { FindWindowExW(None, after, PCWSTR::null(), PCWSTR(title.as_ptr())) };
        let Ok(hwnd) = found else { return };
        let mut pid = 0u32;
        // SAFETY: `hwnd` came from FindWindowExW; `pid` is a live local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == me && hwnd_is_not_tray(hwnd) {
            // SAFETY: `hwnd` is this process's window.
            if unsafe { IsIconic(hwnd) }.as_bool() {
                // SAFETY: as above.
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
            }
            // SAFETY: as above.
            let _ = unsafe { SetForegroundWindow(hwnd) };
            return;
        }
        after = Some(hwnd);
    }
}

/// The tray's hidden window is also titled "Seismo"; it must not be the one brought up.
fn hwnd_is_not_tray(hwnd: HWND) -> bool {
    // SAFETY: looks up the tray window by class; returns an error if there is none.
    match unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) } {
        Ok(tray) => tray != hwnd,
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_claim_per_name() {
        let name = format!("SeismoTest-{}", std::process::id());
        let first = claim(&name).expect("first claim");
        assert!(claim(&name).is_none());
        drop(first);
        assert!(claim(&name).is_some());
    }
}
