//! Which processes have a window on the desktop, to tell "Apps" apart from background
//! processes, the way Task Manager does.

use std::collections::HashSet;

use seismo_core::process::Pid;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

/// Process IDs that own at least one visible, titled, top-level window that is not a tool
/// window and is not hidden by Windows (for example a suspended Store app).
pub fn windowed_pids() -> HashSet<Pid> {
    let mut pids: HashSet<Pid> = HashSet::new();
    let ptr = &mut pids as *mut HashSet<Pid>;
    // SAFETY: `collect_window` only uses the LPARAM as `*mut HashSet<Pid>`, which points to
    // `pids` above; EnumWindows calls it synchronously, so `pids` outlives every call and no
    // other reference to it exists meanwhile.
    let _ = unsafe { EnumWindows(Some(collect_window), LPARAM(ptr as isize)) };
    pids
}

/// Called by EnumWindows once per top-level window.
unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if is_app_window(hwnd) {
        let mut pid = 0u32;
        // SAFETY: `hwnd` comes from EnumWindows and `pid` is a live local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let pids = lparam.0 as *mut HashSet<Pid>;
        // SAFETY: the LPARAM is the pointer passed by `windowed_pids`, valid and unaliased
        // for the whole enumeration (see there).
        let pids = unsafe { &mut *pids };
        pids.insert(pid);
    }
    BOOL(1) // keep enumerating
}

fn is_app_window(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` comes from EnumWindows; these calls only read window state.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    // SAFETY: as above.
    if unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid()) {
        return false;
    }
    // SAFETY: as above.
    if unsafe { GetWindowTextLengthW(hwnd) } == 0 {
        return false;
    }
    // SAFETY: as above.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
        return false;
    }
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a live u32 and its size is passed, as DWMWA_CLOAKED expects.
    let read =
        unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4) };
    read.is_err() || cloaked == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_at_least_the_shell_or_nothing_on_a_headless_runner() {
        // On a desktop, Explorer or another app owns a window; CI runners may have none.
        // Either way the call must not crash, and Seismo's own test process has no window.
        let pids = windowed_pids();
        assert!(!pids.contains(&std::process::id()));
    }
}
