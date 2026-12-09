//! "Start with Windows": an entry in the current user's `Run` key. No admin rights are
//! needed, and the entry is the setting itself, so turning it off in Task Manager's
//! startup list (or deleting it anywhere else) is respected.

use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR};

/// The `Run` key under `HKEY_CURRENT_USER`.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The name of Seismo's entry.
const ENTRY: &str = "Seismo";
/// The argument that starts Seismo in the notification area, without a window.
pub const BACKGROUND_ARG: &str = "--background";

/// The command line Seismo's entry runs.
pub fn command_for(exe: &Path) -> String {
    format!("\"{}\" {BACKGROUND_ARG}", exe.display())
}

/// The command line of Seismo's entry, or `None` if there is none.
pub fn current() -> Option<String> {
    read(RUN_KEY, ENTRY)
}

/// Adds or updates the entry so it starts `exe` in the background.
pub fn enable(exe: &Path) -> windows::core::Result<()> {
    write(RUN_KEY, ENTRY, &command_for(exe))
}

/// Removes the entry. Removing an entry that is not there is not an error.
pub fn disable() -> windows::core::Result<()> {
    delete(RUN_KEY, ENTRY)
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
    use windows::Win32::System::Registry::RegDeleteKeyW;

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
