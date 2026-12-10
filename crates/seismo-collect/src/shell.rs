//! Small things handed to Windows: opening a file or its folder, copying text.

use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// A path that is safe to put inside quotes on Explorer's command line. A process's path
/// comes from another program, and although Windows file systems do not allow a double
/// quote in a name, a network or third-party file system might; a quote or a control
/// character could then add arguments of its own, so such a path is refused.
fn quotable(path: &str) -> std::io::Result<&str> {
    if path.is_empty() || path.chars().any(|c| c == '"' || c.is_control()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the path contains characters Explorer cannot be given",
        ));
    }
    Ok(path)
}

/// Opens File Explorer with the file selected.
pub fn open_file_location(path: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let path = quotable(path)?;
    // Explorer needs the quotes inside the argument: /select,"C:\Program Files\app.exe".
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map(|_| ())
}

/// Opens a file with the app Windows uses for its type, through File Explorer.
pub fn open_file(path: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let path = quotable(path)?;
    // Quoted for paths with spaces.
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("\"{path}\""))
        .spawn()
        .map(|_| ())
}

/// Puts text on the clipboard.
pub fn copy_text(text: &str) -> windows::core::Result<()> {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    let bytes = units.len() * 2;

    // SAFETY: allocates movable global memory of `bytes` bytes; freed below unless the
    // clipboard takes ownership of it.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes)? };
    // SAFETY: `memory` was just allocated and is not locked elsewhere.
    let target = unsafe { GlobalLock(memory) }.cast::<u16>();
    if target.is_null() {
        // SAFETY: `memory` is ours and unused.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: `target` points to at least `bytes` writable bytes (the allocation above), the
    // source is `units` with exactly `units.len()` u16 values, and the two do not overlap.
    unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), target, units.len()) };
    // SAFETY: unlocks the lock taken above; an "error" here only means the count reached 0.
    let _ = unsafe { GlobalUnlock(memory) };

    // SAFETY: opens the clipboard for this thread without an owner window.
    if let Err(e) = unsafe { OpenClipboard(None) } {
        // SAFETY: `memory` is ours and unused.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(e);
    }
    // SAFETY: the clipboard is open by this thread.
    let result = unsafe { EmptyClipboard() }
        // SAFETY: the clipboard is open; on success Windows owns `memory`.
        .and_then(|()| unsafe {
            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0)))
        });
    if result.is_err() {
        // SAFETY: the clipboard did not take `memory`, so it is still ours.
        let _ = unsafe { GlobalFree(Some(memory)) };
    }
    // SAFETY: closes the clipboard opened above.
    let _ = unsafe { CloseClipboard() };
    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_that_could_add_arguments_are_refused() {
        assert!(quotable(r"C:\Program Files\App\app.exe").is_ok());
        assert!(quotable(r#"C:\x\a" /e,"C:\evil.exe"#).is_err());
        assert!(quotable("C:\\x\napp.exe").is_err());
        assert!(quotable("").is_err());
    }
}
