//! Whole-machine numbers: CPU times, memory, the Windows folder.

use seismo_core::process::SystemTimes;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{
    GetLocalTime, GetSystemTimePreciseAsFileTime, GetSystemWindowsDirectoryW, GlobalMemoryStatusEx,
    MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::bytes::utf16z;

/// Milliseconds since this process was created, for start-up measurements.
pub fn ms_since_process_start() -> f64 {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing.
    let me = unsafe { GetCurrentProcess() };
    // SAFETY: the four pointers are to live local FILETIME values.
    if unsafe { GetProcessTimes(me, &mut created, &mut exited, &mut kernel, &mut user) }.is_err() {
        return 0.0;
    }
    // SAFETY: takes no arguments and only reads the system clock.
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    filetime(now).saturating_sub(filetime(created)) as f64 / 10_000.0
}

/// A FILETIME (100-ns intervals since 1601, UTC) as local `YYYY-MM-DD HH:MM:SS`.
pub fn local_datetime(filetime_value: u64) -> Option<String> {
    let ft = FILETIME {
        dwLowDateTime: filetime_value as u32,
        dwHighDateTime: (filetime_value >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    // SAFETY: both pointers are to live locals.
    unsafe { FileTimeToSystemTime(&ft, &mut utc) }.ok()?;
    let mut local = SYSTEMTIME::default();
    // SAFETY: None means the current time zone; both pointers are to live locals.
    unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.ok()?;
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    ))
}

/// A local date and time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// Milliseconds between 1601-01-01 (the FILETIME epoch) and 1970-01-01.
const FILETIME_TO_UNIX_MS: i64 = 11_644_473_600_000;

/// A time in milliseconds since 1970 UTC, in the local time zone, with the daylight saving
/// rules that applied on that date.
pub fn local_time(unix_ms: i64) -> Option<LocalTime> {
    let ticks = u64::try_from(unix_ms.checked_add(FILETIME_TO_UNIX_MS)?)
        .ok()?
        .checked_mul(10_000)?;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    // SAFETY: both pointers are to live locals.
    unsafe { FileTimeToSystemTime(&ft, &mut utc) }.ok()?;
    let mut local = SYSTEMTIME::default();
    // SAFETY: None means the current time zone; both pointers are to live locals.
    unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }.ok()?;
    Some(LocalTime {
        year: local.wYear,
        month: local.wMonth,
        day: local.wDay,
        hour: local.wHour,
        minute: local.wMinute,
        second: local.wSecond,
    })
}

/// Where the PC's power comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerStatus {
    pub on_battery: bool,
    pub battery_saver: bool,
    /// 0 to 100, if the PC has a battery.
    pub battery_percent: Option<u8>,
}

/// The power source and battery saver, or `None` if Windows cannot say where the power
/// comes from.
pub fn power_status() -> Option<PowerStatus> {
    let mut s = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
    // SAFETY: `s` is a live local that Windows fills in.
    unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut s) }.ok()?;
    if s.ACLineStatus == 255 {
        return None;
    }
    Some(PowerStatus {
        // 0 = on battery, 1 = plugged in, 255 = unknown.
        on_battery: s.ACLineStatus == 0,
        battery_saver: s.SystemStatusFlag == 1,
        // 255 = unknown; 128 in BatteryFlag means there is no battery.
        battery_percent: (s.BatteryLifePercent <= 100 && s.BatteryFlag & 128 == 0)
            .then_some(s.BatteryLifePercent),
    })
}

/// Milliseconds since Windows started.
pub fn uptime_ms() -> u64 {
    // SAFETY: takes no arguments and reads a counter.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Windows' accessibility settings that change how Seismo draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accessibility {
    /// High contrast is on: draw with `colors`.
    pub high_contrast: bool,
    /// "Animation effects" is on (Settings, Accessibility, Visual effects).
    pub animations: bool,
    /// The colours of the contrast theme (or the normal ones when it is off), as RGB.
    pub colors: SystemColors,
}

/// Windows' system colours, as RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColors {
    pub window: [u8; 3],
    pub window_text: [u8; 3],
    pub gray_text: [u8; 3],
    pub highlight: [u8; 3],
    pub highlight_text: [u8; 3],
}

/// Reads the high contrast and animation settings. Cheap enough to call every second.
pub fn accessibility() -> Accessibility {
    use windows::Win32::Graphics::Gdi::{
        COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
        GetSysColor, SYS_COLOR_INDEX,
    };
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        SystemParametersInfoW,
    };
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: fills the HIGHCONTRASTW above, whose size is in cbSize and in the second
    // argument; it lives until the call returns.
    let high_contrast = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
        && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
    let mut animations = windows::core::BOOL(1);
    // SAFETY: writes one BOOL into `animations`, a live local.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut animations as *mut windows::core::BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    let rgb = |index: SYS_COLOR_INDEX| {
        // SAFETY: takes a plain colour index and returns its COLORREF (0x00BBGGRR).
        let c = unsafe { GetSysColor(index) };
        [
            (c & 0xff) as u8,
            ((c >> 8) & 0xff) as u8,
            ((c >> 16) & 0xff) as u8,
        ]
    };
    Accessibility {
        high_contrast,
        animations: read.is_err() || animations.as_bool(),
        colors: SystemColors {
            window: rgb(COLOR_WINDOW),
            window_text: rgb(COLOR_WINDOWTEXT),
            gray_text: rgb(COLOR_GRAYTEXT),
            highlight: rgb(COLOR_HIGHLIGHT),
            highlight_text: rgb(COLOR_HIGHLIGHTTEXT),
        },
    }
}

/// Whether Windows apps should use the dark theme, from the user's Personalization setting.
/// `None` if the setting cannot be read.
pub fn apps_use_dark_theme() -> Option<bool> {
    let mut value = 0u32;
    let mut size = 4u32;
    // SAFETY: reads one DWORD into `value`; `size` holds its size in bytes, and both are live
    // locals. The key and value names are static wide strings.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value == 0)
}

/// The local wall-clock time as `HH:MM:SS`, for labels such as "every 1 s · 14:32:07".
pub fn local_clock() -> String {
    // SAFETY: takes no arguments and only reads the system clock.
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

/// Memory for the whole machine, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryStatus {
    pub total: u64,
    pub available: u64,
    /// Committed memory: what programs have asked for, backed by RAM or the page file.
    pub commit_used: u64,
    pub commit_limit: u64,
}

impl MemoryStatus {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

fn filetime(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// CPU times for the whole machine since boot.
pub fn system_times() -> windows::core::Result<SystemTimes> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the three pointers are to live local FILETIME values that outlive the call.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user))? };
    Ok(SystemTimes {
        idle: filetime(idle),
        kernel: filetime(kernel),
        user: filetime(user),
    })
}

pub fn memory_status() -> windows::core::Result<MemoryStatus> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `m` is a live local with dwLength set to its size, as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut m)? };
    Ok(MemoryStatus {
        total: m.ullTotalPhys,
        available: m.ullAvailPhys,
        commit_used: m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile),
        commit_limit: m.ullTotalPageFile,
    })
}

/// The Windows folder, for example `C:\Windows`. Falls back to `C:\Windows`.
pub fn windows_dir() -> String {
    let mut buf = [0u16; 260];
    // SAFETY: the slice is a live local buffer; the API writes at most its length.
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return r"C:\Windows".to_string();
    }
    utf16z(&buf[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_and_uptime_read_sensibly() {
        // Read-only.
        if let Some(p) = power_status() {
            assert!(p.battery_percent.is_none_or(|b| b <= 100));
        }
        assert!(uptime_ms() > 0);
    }

    #[test]
    fn local_time_is_within_a_day_of_utc() {
        // 2026-12-09 10:30:15 UTC. Every time zone is within 14 hours of UTC.
        let t = local_time(1_796_812_215_000).unwrap();
        let minutes_utc = 10 * 60 + 30;
        let minutes_local = i32::from(t.hour) * 60 + i32::from(t.minute);
        let day_shift = match t.day {
            9 => 0,
            10 => 24 * 60,
            8 => -24 * 60,
            d => panic!("unexpected day {d}"),
        };
        let offset = minutes_local + day_shift - minutes_utc;
        assert!(offset.abs() <= 14 * 60, "offset {offset} min");
        assert_eq!(t.second, 15);
        assert_eq!((t.year, t.month), (2026, 12));
        assert!(local_time(i64::MIN).is_none());
    }

    #[test]
    fn system_times_count_up() {
        let a = system_times().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let b = system_times().unwrap();
        assert!(b.kernel + b.user > a.kernel + a.user);
        assert!(
            b.kernel >= b.idle - a.idle,
            "kernel time includes idle time"
        );
    }

    #[test]
    fn memory_numbers_are_consistent() {
        let m = memory_status().unwrap();
        assert!(m.total > 1 << 30, "at least 1 GB of RAM");
        assert!(m.available <= m.total);
        assert!(m.commit_used <= m.commit_limit);
        assert!(m.used() > 0);
    }

    #[test]
    fn formats_a_filetime_as_local_time() {
        // 2026-01-01 00:00:00 UTC. The local result depends on the time zone, so only the
        // shape and the year range are checked.
        let text = local_datetime(134_116_992_000_000_000).unwrap();
        assert_eq!(text.len(), 19);
        assert!(
            text.starts_with("2025-12-3") || text.starts_with("2026-01-01"),
            "{text}"
        );
    }

    #[test]
    fn finds_the_windows_folder() {
        let dir = windows_dir();
        assert!(
            std::path::Path::new(&dir).join("System32").is_dir(),
            "{dir}"
        );
    }
}
