//! Details about one process that need a process handle: exe path and command line, plus
//! the app's friendly name from its exe's version information.
//!
//! These are read on demand, not every second: opening hundreds of processes per sample
//! would cost CPU. Many system processes cannot be opened without admin rights; for those
//! the functions return `None`.

use seismo_core::process::Pid;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{
    STATUS_BUFFER_OVERFLOW, STATUS_BUFFER_TOO_SMALL, STATUS_INFO_LENGTH_MISMATCH,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PWSTR, w};

use crate::bytes::{u16_at, u64_at, utf16_at_pointer};
use crate::handle::ProcessHandle;

/// Full path of the process's exe, for example `C:\Program Files\Google\Chrome\Application\chrome.exe`.
pub fn exe_path(pid: Pid) -> Option<String> {
    let process = ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    // Most paths fit in 1,024 units; a long path (up to 32,767 units) gets a second try,
    // so a program cannot hide its path, and pass for a Windows process, by being deep.
    for size in [1024usize, 32_768] {
        let mut buf = vec![0u16; size];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` is a live buffer of `len` UTF-16 units; Windows writes at most that
        // many and stores the written length in `len`. The handle stays open during the call.
        let read = unsafe {
            QueryFullProcessImageNameW(
                process.raw(),
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        if read.is_ok() {
            buf.truncate(len as usize);
            return Some(String::from_utf16_lossy(&buf));
        }
    }
    None
}

/// The command line the process was started with.
pub fn command_line(pid: Pid) -> Option<String> {
    let process = ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buf = vec![0u8; 4096];
    loop {
        let mut needed = 0u32;
        // SAFETY: the pointer and length describe `buf`, which is alive and not moved during
        // the call; `needed` is a live local; the handle stays open.
        let status = unsafe {
            NtQueryInformationProcess(
                process.raw(),
                ProcessCommandLineInformation,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut needed,
            )
        };
        if [
            STATUS_INFO_LENGTH_MISMATCH,
            STATUS_BUFFER_TOO_SMALL,
            STATUS_BUFFER_OVERFLOW,
        ]
        .contains(&status)
            && needed as usize > buf.len()
        {
            buf.resize(needed as usize, 0);
            continue;
        }
        status.ok().ok()?;
        return parse_unicode_string(&buf, buf.as_ptr() as usize);
    }
}

/// The result starts with a UNICODE_STRING (length in bytes, then a pointer to the text,
/// which follows it in the same buffer).
fn parse_unicode_string(buf: &[u8], base: usize) -> Option<String> {
    let len = usize::from(u16_at(buf, 0)?);
    let ptr = u64_at(buf, 8)?;
    if len == 0 || ptr == 0 {
        return Some(String::new());
    }
    utf16_at_pointer(buf, base, ptr, len)
}

/// The "File description" from the exe's version information, for example "Google Chrome".
pub fn file_description(path: &str) -> Option<String> {
    let wide = HSTRING::from(path);
    // SAFETY: `wide` is a NUL-terminated path that outlives the call.
    let size = unsafe { GetFileVersionInfoSizeW(&wide, None) };
    if size == 0 {
        return None;
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: `block` holds exactly `size` bytes, which is what the API may write.
    unsafe { GetFileVersionInfoW(&wide, None, size, block.as_mut_ptr().cast()).ok()? };
    let base = block.as_ptr() as usize;

    // The translation table lists language and code page pairs; use the first.
    let (ptr, len) = ver_query(&block, w!("\\VarFileInfo\\Translation"))?;
    let at = usize::try_from(ptr).ok()?.checked_sub(base)?;
    if len < 4 {
        return None;
    }
    let lang = u16_at(&block, at)?;
    let codepage = u16_at(&block, at + 2)?;
    let key = HSTRING::from(format!(
        "\\StringFileInfo\\{lang:04x}{codepage:04x}\\FileDescription"
    ));
    let (ptr, chars) = ver_query(&block, &key)?;
    let text = utf16_at_pointer(&block, base, ptr, chars as usize * 2)?;
    let text = text.trim_end_matches('\0').trim();
    // A label, not a document: an exe can put any amount of text here, and the name is
    // drawn and searched every second.
    let text: String = text.chars().take(MAX_LABEL).collect();
    (!text.is_empty()).then_some(text)
}

/// The longest app name Seismo keeps from an exe's version information, in characters.
const MAX_LABEL: usize = 120;

/// Looks up a value in a version-information block. Returns a pointer into the block and
/// the value's length (bytes for binary values, characters for text).
fn ver_query(
    block: &[u8],
    key: impl windows::core::Param<windows::core::PCWSTR>,
) -> Option<(u64, u32)> {
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: `block` is a complete block filled by GetFileVersionInfoW and outlives the
    // call; Windows stores a pointer into that block in `ptr` and the length in `len`.
    let found = unsafe { VerQueryValueW(block.as_ptr().cast(), key, &mut ptr, &mut len) };
    (found.as_bool() && !ptr.is_null()).then_some((ptr as u64, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_process_exe_path_and_command_line() {
        let me = std::process::id();
        let path = exe_path(me).expect("a process can open itself");
        let actual = std::env::current_exe().unwrap();
        assert!(
            path.eq_ignore_ascii_case(&actual.to_string_lossy()),
            "{path} vs {actual:?}"
        );
        let cmd = command_line(me).expect("command line of own process");
        let exe_name = actual.file_stem().unwrap().to_string_lossy().to_string();
        assert!(cmd.contains(&exe_name), "{cmd}");
    }

    #[test]
    fn protected_processes_return_none_instead_of_failing() {
        // PID 4 is the System process; a normal user cannot read its path.
        assert_eq!(command_line(4), None);
    }

    #[test]
    fn reads_the_description_of_a_windows_exe() {
        let notepad = format!("{}\\System32\\notepad.exe", crate::system::windows_dir());
        let explorer = format!("{}\\explorer.exe", crate::system::windows_dir());
        let found = [notepad, explorer].iter().find_map(|p| file_description(p));
        let text = found.expect("Notepad or Explorer has version information");
        assert!(!text.is_empty() && !text.contains('\0'));
    }

    #[test]
    fn a_missing_file_has_no_description() {
        assert_eq!(file_description(r"C:\no\such\file.exe"), None);
    }

    #[test]
    fn parses_an_empty_command_line() {
        let buf = [0u8; 16];
        assert_eq!(parse_unicode_string(&buf, 0x1000).as_deref(), Some(""));
    }
}
