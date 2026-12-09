//! "Start with Windows": an entry in the current user's `Run` key. No admin rights are
//! needed. The entry is the setting itself: turning Seismo off in Task Manager's startup
//! list or in Windows Settings (which keep the entry and mark it disabled under
//! `StartupApproved`) shows as off in Seismo too, and turning it on in Seismo clears that
//! mark.

use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR};

/// The `Run` key under `HKEY_CURRENT_USER`.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager and Windows Settings mark startup entries as on or off.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// The name of Seismo's entry.
const ENTRY: &str = "Seismo";
/// The argument that starts Seismo in the notification area, without a window.
pub const BACKGROUND_ARG: &str = "--background";

/// The command line Seismo's entry runs.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\" {BACKGROUND_ARG}", exe.display())
}

/// The command line of Seismo's entry, or `None` if there is none or it was turned off
/// in Task Manager or Windows Settings.
pub fn current() -> Option<String> {
    let command = read(RUN_KEY, ENTRY)?;
    (approved(APPROVED_KEY, ENTRY) != Some(false)).then_some(command)
}

/// Adds or updates the entry so it starts `exe` in the background, and clears a "disabled"
/// mark Task Manager may have left.
pub fn enable(exe: &Path) -> windows::core::Result<()> {
    write(RUN_KEY, ENTRY, &command_for(exe))?;
    delete(APPROVED_KEY, ENTRY)
}

/// Removes the entry and any mark for it. Removing what is not there is not an error.
pub fn disable() -> windows::core::Result<()> {
    delete(RUN_KEY, ENTRY)?;
    delete(APPROVED_KEY, ENTRY)
}

/// What Task Manager and Windows Settings say about a startup entry: `Some(false)` if
/// turned off, `Some(true)` if turned on, `None` if they never touched it (on). The value
/// is 12 bytes; the first byte is even when on (2, 6) and odd when off (3, 7).
fn approved(key: &str, name: &str) -> Option<bool> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buf = [0u8; 64];
    let mut size = buf.len() as u32;
    // SAFETY: `buf` is a live local of `size` bytes that receives the value; the key and
    // value names are wide strings that live until the call returns.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() || size == 0 {
        return None;
    }
    Some(buf[0] & 1 == 0)
}

fn read(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: `buf` is a live local of `size` bytes that receives the string; the key and
    // value names are wide strings that live until the call returns.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    // `size` counts bytes, including the terminating zero.
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn write(key: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `data` is a zero-terminated wide string whose size in bytes is passed; the
    // key and value names live until the call returns. RegSetKeyValueW creates the key if
    // it is missing.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    };
    status.ok()
}

fn delete(key: &str, name: &str) -> windows::core::Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: the key and value names are wide strings that live until the call returns.
    let status: WIN32_ERROR = unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    status.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{REG_BINARY, RegDeleteKeyW};

    fn write_binary(key: &str, name: &str, value: &[u8]) {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        // SAFETY: `value` is a live slice whose length is passed; the names live until the
        // call returns.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                REG_BINARY.0,
                Some(value.as_ptr().cast()),
                value.len() as u32,
            )
        }
        .ok()
        .unwrap();
    }

    #[test]
    fn reads_the_task_manager_mark() {
        let key = format!(r"Software\SeismoTestApproved{}", std::process::id());
        assert_eq!(approved(&key, "Seismo"), None);
        write_binary(&key, "Seismo", &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(approved(&key, "Seismo"), Some(false));
        write_binary(&key, "Seismo", &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(approved(&key, "Seismo"), Some(true));
        write_binary(&key, "Seismo", &[7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(approved(&key, "Seismo"), Some(false));
        delete(&key, "Seismo").unwrap();
        assert_eq!(approved(&key, "Seismo"), None);
        let key = HSTRING::from(key);
        // SAFETY: deletes the empty test key made above; the name lives until the call returns.
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) }
            .ok()
            .unwrap();
    }

    #[test]
    fn writes_reads_and_deletes_a_value() {
        // A key of the test's own, so the real startup entries are never touched.
        let key = format!(r"Software\SeismoTest{}", std::process::id());
        assert_eq!(read(&key, "Seismo"), None);
        let exe = Path::new(r"C:\Program Files\Seismo\seismo.exe");
        write(&key, "Seismo", &command_for(exe)).unwrap();
        assert_eq!(
            read(&key, "Seismo").as_deref(),
            Some(r#""C:\Program Files\Seismo\seismo.exe" --background"#)
        );
        delete(&key, "Seismo").unwrap();
        assert_eq!(read(&key, "Seismo"), None);
        // Deleting again is fine.
        delete(&key, "Seismo").unwrap();
        let key = HSTRING::from(key);
        // SAFETY: deletes the empty test key made above; the name lives until the call returns.
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) }
            .ok()
            .unwrap();
    }
}
