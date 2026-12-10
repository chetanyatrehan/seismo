//! Seismo's icon in the notification area (the system tray), and the hidden window that
//! receives its clicks. The same window lets a second copy of Seismo ask this one to show
//! itself (see `instance`).
//!
//! The window lives on the UI thread, whose message loop (run by Slint) delivers its
//! messages. The handler the app gives is called from that loop; it should only schedule
//! work, not run it, because a menu may be open.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_NOSOUND,
    NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, GetSystemMetrics, HICON, LR_DEFAULTCOLOR,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_ENDSESSION, WM_NULL, WNDCLASSW,
    WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

/// The class name of the hidden window; a second copy of Seismo looks for it.
pub const WINDOW_CLASS: PCWSTR = w!("SeismoTrayWindow");
/// Sent to the hidden window by a second copy of Seismo: show the window.
pub const WM_SHOW_REQUEST: u32 = WM_APP + 2;
/// Sent to the hidden window by `seismo --quit` (the installer): quit like the menu does.
pub const WM_QUIT_REQUEST: u32 = WM_APP + 3;
/// The icon's clicks arrive as this message.
const WM_TRAY: u32 = WM_APP + 1;
/// Enter or Space on the icon, with NOTIFYICON_VERSION_4.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const ICON_ID: u32 = 1;
const MENU_OPEN: usize = 1;
const MENU_QUIT: usize = 2;

/// What the user asked for through the icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// A click on the icon, "Open Seismo" in its menu, or a second copy of Seismo.
    Open,
    /// "Quit Seismo" in the icon's menu.
    Quit,
    /// The user clicked the notification Seismo showed last.
    NotificationClicked,
    /// Windows is signing out or shutting down. The process ends as soon as the handler
    /// returns, so the handler must finish its work at once, not schedule it.
    EndSession,
}

/// The app's handler for the icon's events.
type Handler = Box<dyn Fn(TrayEvent)>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = RefCell::new(None);
    /// The icon that should be shown, to add it again when Explorer restarts or when the
    /// first try failed (the taskbar may not be ready yet at sign-in).
    static ADDED: RefCell<Option<NOTIFYICONDATAW>> = const { RefCell::new(None) };
    /// Whether the icon is in the notification area now.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn emit(event: TrayEvent) {
    HANDLER.with(|h| {
        if let Some(handler) = h.borrow().as_ref() {
            handler(event);
        }
    });
}

/// The icon and its hidden window. Dropping it removes the icon.
pub struct Tray {
    hwnd: HWND,
    icon: HICON,
    tooltip: String,
}

/// The size Windows wants for small icons such as the tray icon, in pixels: 16 at 100%
/// display scaling, 20 at 125%, 24 at 150%, 32 at 200%.
pub fn small_icon_size() -> u32 {
    // SAFETY: reads a system metric; takes and returns plain values.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    u32::try_from(size)
        .ok()
        .filter(|s| (8..=256).contains(s))
        .unwrap_or(16)
}

impl Tray {
    /// Creates the hidden window. The icon is drawn from `rgba` (`size` x `size` pixels,
    /// straight alpha) and is not shown until [`Tray::show`].
    pub fn new(
        rgba: &[u8],
        size: u32,
        tooltip: &str,
        handler: impl Fn(TrayEvent) + 'static,
    ) -> windows::core::Result<Tray> {
        let icon = icon_from_rgba(rgba, size)?;
        // SAFETY: None asks for the exe's own module handle, which needs no freeing.
        let instance = unsafe { GetModuleHandleW(None) }?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        // SAFETY: `class` is fully set up and its strings are static. Registering a second
        // time fails harmlessly, so the result is not checked.
        unsafe { RegisterClassW(&class) };
        // A plain hidden top-level window rather than a message-only one, because only
        // top-level windows hear that Explorer restarted ("TaskbarCreated").
        // SAFETY: the class was registered above; the window is never shown.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                WINDOW_CLASS,
                w!("Seismo"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        };
        let hwnd = match hwnd {
            Ok(h) => h,
            Err(e) => {
                // SAFETY: the icon was created above and is not used anywhere else.
                let _ = unsafe { DestroyIcon(icon) };
                return Err(e);
            }
        };
        // SAFETY: the name is a static wide string.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        TASKBAR_CREATED.with(|c| c.set(taskbar_created));
        HANDLER.with(|h| *h.borrow_mut() = Some(Box::new(handler)));
        Ok(Tray {
            hwnd,
            icon,
            tooltip: tooltip.to_string(),
        })
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        copy_wide(&mut d.szTip, &self.tooltip);
        d
    }

    /// Shows the icon. Showing it again does nothing. If it fails, the icon is added as
    /// soon as Explorer says the taskbar is ready, and calling this again retries.
    pub fn show(&mut self) -> windows::core::Result<()> {
        if self.is_shown() {
            return Ok(());
        }
        let d = self.data();
        ADDED.with(|a| *a.borrow_mut() = Some(d));
        add(&d)
    }

    /// Removes the icon. The hidden window stays.
    pub fn hide(&mut self) {
        ADDED.with(|a| *a.borrow_mut() = None);
        if !self.is_shown() {
            return;
        }
        let d = self.data();
        // SAFETY: `d` is a live, fully set up NOTIFYICONDATAW for the icon added in `show`.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &d) };
        SHOWN.with(|s| s.set(false));
    }

    /// Whether the icon is in the notification area now.
    pub fn is_shown(&self) -> bool {
        SHOWN.with(Cell::get)
    }

    /// A one-time notification next to the icon, for example that Seismo keeps running.
    pub fn notify(&self, title: &str, text: &str) {
        if !self.is_shown() {
            return;
        }
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        // Quiet: no sound, and nothing while Windows' Do not disturb is on.
        d.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        copy_wide(&mut d.szInfoTitle, title);
        copy_wide(&mut d.szInfo, text);
        // SAFETY: `d` is a live, fully set up NOTIFYICONDATAW for the icon that is shown.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.hide();
        SHOWN.with(|s| s.set(false));
        HANDLER.with(|h| *h.borrow_mut() = None);
        // SAFETY: the window was created by `new` on this thread and is destroyed once.
        let _ = unsafe { DestroyWindow(self.hwnd) };
        // SAFETY: the icon was created by `new`; the tray no longer uses it.
        let _ = unsafe { DestroyIcon(self.icon) };
    }
}

/// Adds the icon and asks for the version 4 behaviour (one message per click, with the
/// position for the menu). An icon that is already there counts as added.
fn add(d: &NOTIFYICONDATAW) -> windows::core::Result<()> {
    // SAFETY: `d` is a live, fully set up NOTIFYICONDATAW.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, d) }.as_bool();
    // SAFETY: as above; succeeds only if the icon exists already.
    if !added && !unsafe { Shell_NotifyIconW(NIM_MODIFY, d) }.as_bool() {
        return Err(windows::core::Error::from_thread());
    }
    SHOWN.with(|s| s.set(true));
    let mut v = *d;
    v.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: as above, with the version field set.
    let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &v) };
    Ok(())
}

/// Copies `s` into a fixed wide-string field, cut to fit, with the terminating zero.
fn copy_wide(field: &mut [u16], s: &str) {
    let max = field.len().saturating_sub(1);
    let mut n = 0;
    for (slot, unit) in field.iter_mut().zip(s.encode_utf16().take(max)) {
        *slot = unit;
        n += 1;
    }
    if let Some(end) = field.get_mut(n) {
        *end = 0;
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            // Version 4: the event is in the low word of lparam, the position in wparam.
            let event = (lparam.0 as u32) & 0xFFFF;
            match event {
                NIN_SELECT | NIN_KEYSELECT => emit(TrayEvent::Open),
                NIN_BALLOONUSERCLICK => emit(TrayEvent::NotificationClicked),
                WM_CONTEXTMENU => {
                    let x = i32::from((wparam.0 & 0xFFFF) as u16 as i16);
                    let y = i32::from(((wparam.0 >> 16) & 0xFFFF) as u16 as i16);
                    show_menu(hwnd, x, y);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_SHOW_REQUEST => {
            emit(TrayEvent::Open);
            LRESULT(0)
        }
        WM_QUIT_REQUEST => {
            emit(TrayEvent::Quit);
            LRESULT(0)
        }
        // Programs such as `taskkill` (without /F) or an installer ask every window to
        // close. This hidden window must stay: Seismo would keep running without an icon.
        WM_CLOSE => LRESULT(0),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                emit(TrayEvent::EndSession);
            }
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR_CREATED.with(Cell::get) => {
            // Explorer (re)started and has no icons: add Seismo's again.
            SHOWN.with(|s| s.set(false));
            let wanted = ADDED.with(|a| *a.borrow());
            if let Some(d) = wanted {
                let _ = add(&d);
            }
            LRESULT(0)
        }
        // SAFETY: passes the message on unchanged, as every window procedure must.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn show_menu(hwnd: HWND, x: i32, y: i32) {
    // SAFETY: creates an empty menu; it is destroyed below.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    // SAFETY: `menu` is the menu created above; the labels are static wide strings.
    let _ = unsafe { AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open Seismo")) };
    // SAFETY: as above; a separator has no label.
    let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
    // SAFETY: as above.
    let _ = unsafe { AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit Seismo")) };
    // The menu only closes when clicking elsewhere if its window is in the foreground.
    // SAFETY: `hwnd` is the tray's own window.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    // SAFETY: `menu` and `hwnd` are live; with TPM_RETURNCMD the result is the chosen item.
    let chosen = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            x,
            y,
            None,
            hwnd,
            None,
        )
    };
    // Documented workaround so the menu works the next time too.
    // SAFETY: posts an empty message to the tray's own window.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    // SAFETY: the menu was created above and is not used after this.
    let _ = unsafe { DestroyMenu(menu) };
    match chosen.0 as usize {
        MENU_OPEN => emit(TrayEvent::Open),
        MENU_QUIT => emit(TrayEvent::Quit),
        _ => {}
    }
}

/// An icon from `size` x `size` RGBA pixels with straight alpha, built as the in-memory
/// form of an .ico image: a bitmap header, the colour pixels bottom-up in BGRA, and an
/// all-zero mask (the alpha channel does the masking).
pub fn icon_from_rgba(rgba: &[u8], size: u32) -> windows::core::Result<HICON> {
    let n = size as usize;
    if rgba.len() != n * n * 4 {
        return Err(windows::core::Error::from(
            windows::Win32::Foundation::E_INVALIDARG,
        ));
    }
    let bytes = ico_bitmap(rgba, size);
    // SAFETY: `bytes` is a complete icon bitmap (header, pixels and mask) for a `size` x
    // `size` icon; 0x00030000 is the format version Windows expects.
    unsafe {
        CreateIconFromResourceEx(
            &bytes,
            true,
            0x0003_0000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
    }
}

/// The bytes [`icon_from_rgba`] passes to Windows.
fn ico_bitmap(rgba: &[u8], size: u32) -> Vec<u8> {
    let n = size as usize;
    let mask_row = n.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + n * n * 4 + mask_row * n);
    let push32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    // BITMAPINFOHEADER. The height counts the colour bitmap and the mask together.
    push32(&mut out, 40);
    push32(&mut out, size);
    push32(&mut out, size * 2);
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    push32(&mut out, 0); // BI_RGB
    push32(&mut out, (n * n * 4 + mask_row * n) as u32);
    for _ in 0..4 {
        push32(&mut out, 0);
    }
    for row in (0..n).rev() {
        for px in rgba[row * n * 4..(row + 1) * n * 4].as_chunks::<4>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    out.resize(out.len() + mask_row * n, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_bitmaps_have_the_right_layout() {
        let size = 16;
        let mut rgba = vec![0u8; 16 * 16 * 4];
        // Top-left pixel: opaque red.
        rgba[..4].copy_from_slice(&[255, 0, 0, 255]);
        let b = ico_bitmap(&rgba, size);
        assert_eq!(b.len(), 40 + 16 * 16 * 4 + 4 * 16);
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()), 32);
        // Bottom-up: the top-left pixel is the first pixel of the last row, in BGRA.
        let at = 40 + 15 * 16 * 4;
        assert_eq!(&b[at..at + 4], &[0, 0, 255, 255]);
    }

    #[test]
    fn windows_accepts_the_icon() {
        let size = 20;
        let rgba = vec![128u8; (size * size * 4) as usize];
        let icon = icon_from_rgba(&rgba, size).unwrap();
        // SAFETY: the icon was just created by this test.
        unsafe { DestroyIcon(icon) }.unwrap();
        assert!(icon_from_rgba(&rgba[..10], size).is_err());
    }

    #[test]
    fn wide_strings_are_cut_and_terminated() {
        let mut field = [7u16; 5];
        copy_wide(&mut field, "abcdefgh");
        assert_eq!(field, [97, 98, 99, 100, 0]);
        let mut field = [7u16; 5];
        copy_wide(&mut field, "ab");
        assert_eq!(&field[..3], &[97, 98, 0]);
    }

    #[test]
    fn the_small_icon_size_is_sensible() {
        let s = small_icon_size();
        assert!((8..=256).contains(&s));
    }
}
