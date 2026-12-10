//! One Seismo per user session. Opening Seismo while it already runs (for example in the
//! notification area) shows the running window instead of starting a second recorder.

use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::Threading::{CreateMutexW, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowExW, FindWindowW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsZoomed, PostMessageW, SW_RESTORE, SWP_NOACTIVATE,
    SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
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

/// Asks the running Seismo to quit, as "Quit Seismo" in its icon's menu does. Returns its
/// process ID, or `None` if its hidden window was not found (it may still be starting).
pub fn ask_to_quit() -> Option<u32> {
    // SAFETY: looks up a top-level window by its class name, a static wide string.
    let hwnd = unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) }.ok()?;
    let mut pid = 0u32;
    // SAFETY: `hwnd` came from FindWindowW; `pid` is a live local.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: posts a message to the window found above.
    unsafe { PostMessageW(Some(hwnd), WM_QUIT_REQUEST, WPARAM(0), LPARAM(0)) }.ok()?;
    (pid != 0).then_some(pid)
}

/// Waits up to `timeout` for process `pid` to end. `true` once it has ended (or cannot be
/// found any more), `false` if it is still running.
pub fn wait_for_exit(pid: u32, timeout: std::time::Duration) -> bool {
    let Ok(process) = crate::handle::ProcessHandle::open(pid, PROCESS_SYNCHRONIZE) else {
        // Opening fails when no process has that ID any more.
        return true;
    };
    let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the handle has SYNCHRONIZE access and stays open until the wait returns.
    let waited = unsafe { WaitForSingleObject(process.raw(), ms) };
    waited == windows::Win32::Foundation::WAIT_OBJECT_0
}

/// Brings this process's top-level window titled `title` to the front, restoring it if it
/// is minimized.
pub fn bring_to_front(title: &str) {
    let Some(hwnd) = own_window(title) else {
        return;
    };
    // SAFETY: `hwnd` is this process's window.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
    // SAFETY: as above.
    let _ = unsafe { SetForegroundWindow(hwnd) };
}

/// Keeps this process's window titled `title` on its screen. Windows opens each new window
/// a little lower and further right than the last, and at 150% or 200% display scale the
/// window can be taller than the screen, so its bottom could end up under the taskbar.
/// Moves the window inside the monitor's work area (the screen without the taskbar), and
/// if it is larger than that, makes it 92% of the work area, centred. A maximized or
/// minimized window is left alone.
pub fn fit_on_screen(title: &str) {
    let Some(hwnd) = own_window(title) else {
        return;
    };
    // SAFETY: `hwnd` is this process's window.
    if unsafe { IsZoomed(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
        return;
    }
    let mut rect = RECT::default();
    // SAFETY: as above; `rect` is a live local.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    // SAFETY: as above; returns the nearest monitor, never null with this flag.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `monitor` came from MonitorFromWindow; `info` is live and its size is set.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let Some((x, y, w, h)) = fit(rect, info.rcWork) else {
        return;
    };
    // SAFETY: as above; moves and sizes the window without changing its z-order or focus.
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// The primary monitor's work area (the screen without the taskbar) in physical pixels,
/// and its display scale (1.0 at 100%, 2.0 at 200%), where a new window opens.
pub fn primary_work_area() -> Option<(RECT, f32)> {
    // SAFETY: takes plain values; with this flag it returns the primary monitor.
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `monitor` came from MonitorFromPoint; `info` is live and its size is set.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    // SAFETY: as above; writes two u32s into live locals.
    let scale =
        match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
            Ok(()) if dpi_x > 0 => dpi_x as f32 / 96.0,
            _ => 1.0,
        };
    Some((info.rcWork, scale))
}

/// Logical pixels Windows adds around a window's content: the borders and the title bar.
const FRAME: (f32, f32) = (16.0, 40.0);

/// The first window's place on a work area of `work` physical pixels: centred, with its
/// content at most `want` logical pixels and the whole window at most 92% of the work
/// area. Returns the window's position in physical pixels and the content's size in
/// logical pixels.
pub fn first_placement(work: RECT, scale: f32, want: (f32, f32)) -> ((i32, i32), (f32, f32)) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (work_w, work_h) = (
        (work.right - work.left) as f32,
        (work.bottom - work.top) as f32,
    );
    let w = want.0.min(work_w * 0.92 / scale - FRAME.0);
    let h = want.1.min(work_h * 0.92 / scale - FRAME.1);
    let x = work.left + ((work_w - (w + FRAME.0) * scale) / 2.0).round() as i32;
    let y = work.top + ((work_h - (h + FRAME.1) * scale) / 2.0).round() as i32;
    ((x, y), (w, h))
}

/// Where a window at `window` should go to lie inside `work`: `None` if it already does.
fn fit(window: RECT, work: RECT) -> Option<(i32, i32, i32, i32)> {
    let (mut w, mut h) = (window.right - window.left, window.bottom - window.top);
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    if work_w <= 0 || work_h <= 0 {
        return None;
    }
    let (x, y) = if w > work_w || h > work_h {
        w = w.min(work_w * 92 / 100);
        h = h.min(work_h * 92 / 100);
        (work.left + (work_w - w) / 2, work.top + (work_h - h) / 2)
    } else {
        (
            window.left.clamp(work.left, work.right - w),
            window.top.clamp(work.top, work.bottom - h),
        )
    };
    let unchanged = (x, y, w, h)
        == (
            window.left,
            window.top,
            window.right - window.left,
            window.bottom - window.top,
        );
    (!unchanged).then_some((x, y, w, h))
}

/// This process's top-level window titled `title`, not the tray's hidden window.
fn own_window(title: &str) -> Option<HWND> {
    let title = HSTRING::from(title);
    let me = std::process::id();
    let mut after: Option<HWND> = None;
    // At most a few windows share a title; the bound guards against an endless loop.
    for _ in 0..64 {
        // SAFETY: finds the next top-level window with this title after `after`.
        let found = unsafe { FindWindowExW(None, after, PCWSTR::null(), PCWSTR(title.as_ptr())) };
        let hwnd = found.ok()?;
        let mut pid = 0u32;
        // SAFETY: `hwnd` came from FindWindowExW; `pid` is a live local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == me && hwnd_is_not_tray(hwnd) {
            return Some(hwnd);
        }
        after = Some(hwnd);
    }
    None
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

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_first_window_opens_centred_and_fits() {
        let work = rect(0, 0, 1920, 1032);
        // 100%: the wanted size, centred.
        assert_eq!(
            first_placement(work, 1.0, (1120.0, 680.0)),
            ((392, 156), (1120.0, 680.0))
        );
        // 200%: 1120 x 680 would be 2240 x 1360 pixels; it gets 92% of the work area.
        let ((x, y), (w, h)) = first_placement(work, 2.0, (1120.0, 680.0));
        assert_eq!(
            (w, h),
            (1920.0 * 0.92 / 2.0 - 16.0, 1032.0 * 0.92 / 2.0 - 40.0)
        );
        assert_eq!((x, y), (77, 41));
        // A work area that does not start at 0.
        assert_eq!(
            first_placement(rect(1920, 40, 3840, 1080), 1.0, (1000.0, 600.0)),
            ((2372, 240), (1000.0, 600.0))
        );
    }

    #[test]
    fn windows_are_kept_on_the_screen() {
        // A 1080p screen with a 48 px taskbar at the bottom.
        let work = rect(0, 0, 1920, 1032);
        // Inside: left alone.
        assert_eq!(fit(rect(100, 100, 1200, 800), work), None);
        // Opened too low: moved up, same size.
        assert_eq!(
            fit(rect(224, 224, 1642, 1121), work),
            Some((224, 1032 - 897, 1418, 897))
        );
        // Off the left edge: moved right.
        assert_eq!(fit(rect(-50, 10, 950, 610), work), Some((0, 10, 1000, 600)));
        // Taller than the screen (200% scale): 92% of the work area, centred.
        assert_eq!(
            fit(rect(128, 128, 2386, 1535), work),
            Some((77, 41, 1766, 949))
        );
        // A work area that does not start at 0 (taskbar at the top, second monitor).
        assert_eq!(
            fit(rect(1950, 0, 2950, 700), rect(1920, 40, 3840, 1080)),
            Some((1950, 40, 1000, 700))
        );
    }

    #[test]
    fn only_one_claim_per_name() {
        let name = format!("SeismoTest-{}", std::process::id());
        let first = claim(&name).expect("first claim");
        assert!(claim(&name).is_none());
        drop(first);
        assert!(claim(&name).is_some());
    }
}
