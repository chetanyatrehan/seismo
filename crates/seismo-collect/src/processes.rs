//! Reads every process with one `NtQuerySystemInformation(SystemProcessInformation)` call.
//!
//! This call works without admin rights and covers every process, even ones that cannot be
//! opened, which makes it the cheapest way to sample once per second.

use seismo_core::process::ProcessSample;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::{STATUS_BUFFER_TOO_SMALL, STATUS_INFO_LENGTH_MISMATCH};

use crate::bytes::{u16_at, u32_at, u64_at, utf16_at_pointer};

#[cfg(not(target_pointer_width = "64"))]
compile_error!("The SYSTEM_PROCESS_INFORMATION offsets below are for 64-bit Windows.");

// Offsets of the fields Seismo reads in a 64-bit SYSTEM_PROCESS_INFORMATION entry.
const NEXT_ENTRY_OFFSET: usize = 0x00;
const NUMBER_OF_THREADS: usize = 0x04;
const WORKING_SET_PRIVATE_SIZE: usize = 0x08;
const CREATE_TIME: usize = 0x20;
const USER_TIME: usize = 0x28;
const KERNEL_TIME: usize = 0x30;
const IMAGE_NAME_LENGTH: usize = 0x38;
const IMAGE_NAME_BUFFER: usize = 0x40;
const UNIQUE_PROCESS_ID: usize = 0x50;
const INHERITED_FROM_PROCESS_ID: usize = 0x58;
const HANDLE_COUNT: usize = 0x60;
const SESSION_ID: usize = 0x64;
const READ_TRANSFER_COUNT: usize = 0xE8;
const WRITE_TRANSFER_COUNT: usize = 0xF0;
const OTHER_TRANSFER_COUNT: usize = 0xF8;
/// Size of the fixed part of an entry; thread entries follow it. Used to build test buffers.
#[cfg(test)]
const ENTRY_SIZE: usize = 0x100;

/// Fills `buffer` with the process list and parses it. The buffer is kept by the caller and
/// grows when Windows says it is too small, so after the first sample no memory is
/// allocated for it again.
pub fn read_processes(buffer: &mut Vec<u8>) -> windows::core::Result<Vec<ProcessSample>> {
    if buffer.is_empty() {
        buffer.resize(512 * 1024, 0);
    }
    loop {
        let mut needed = 0u32;
        let len = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: the pointer and `len` describe `buffer`, which is alive and not moved or
        // resized during the call; `needed` is a live local. Windows writes at most `len`
        // bytes.
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buffer.as_mut_ptr().cast(),
                len,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH || status == STATUS_BUFFER_TOO_SMALL {
            // Processes can start between two calls, so ask for some room to spare.
            let grow_to = (needed as usize).max(buffer.len()) + 64 * 1024;
            buffer.resize(grow_to, 0);
            continue;
        }
        status.ok()?;
        let filled = (needed as usize).min(buffer.len());
        return Ok(parse_processes(&buffer[..filled], buffer.as_ptr() as usize));
    }
}

/// Parses the list of entries. `base` is the address of `buf[0]`, needed because each
/// entry's image name is a pointer into the same buffer.
pub fn parse_processes(buf: &[u8], base: usize) -> Vec<ProcessSample> {
    let mut out = Vec::with_capacity(400);
    let mut at = 0usize;
    loop {
        if let Some(p) = parse_entry(buf, base, at) {
            out.push(p);
        }
        match u32_at(buf, at + NEXT_ENTRY_OFFSET) {
            Some(0) | None => break,
            Some(next) => match at.checked_add(next as usize) {
                Some(n) if n < buf.len() => at = n,
                _ => break,
            },
        }
    }
    out
}

fn parse_entry(buf: &[u8], base: usize, at: usize) -> Option<ProcessSample> {
    let pid = u32::try_from(u64_at(buf, at + UNIQUE_PROCESS_ID)?).ok()?;
    let name_len = usize::from(u16_at(buf, at + IMAGE_NAME_LENGTH)?);
    let name_ptr = u64_at(buf, at + IMAGE_NAME_BUFFER)?;
    let name = if name_ptr == 0 || name_len == 0 {
        // Windows gives no name for these two.
        if pid == 0 {
            "System Idle Process".to_string()
        } else {
            "System".to_string()
        }
    } else {
        utf16_at_pointer(buf, base, name_ptr, name_len)?
    };
    Some(ProcessSample {
        pid,
        parent_pid: u32::try_from(u64_at(buf, at + INHERITED_FROM_PROCESS_ID)?).unwrap_or(0),
        name,
        create_time: u64_at(buf, at + CREATE_TIME)?,
        cpu_time: u64_at(buf, at + USER_TIME)?.saturating_add(u64_at(buf, at + KERNEL_TIME)?),
        private_working_set: u64_at(buf, at + WORKING_SET_PRIVATE_SIZE)?,
        io_read_bytes: u64_at(buf, at + READ_TRANSFER_COUNT)?,
        io_write_bytes: u64_at(buf, at + WRITE_TRANSFER_COUNT)?,
        io_other_bytes: u64_at(buf, at + OTHER_TRANSFER_COUNT)?,
        threads: u32_at(buf, at + NUMBER_OF_THREADS)?,
        handles: u32_at(buf, at + HANDLE_COUNT)?,
        session_id: u32_at(buf, at + SESSION_ID)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a buffer the way Windows lays it out: entries, each followed by its name.
    fn fake_buffer(entries: &[(u32, &str, u64)], base: usize) -> Vec<u8> {
        let mut buf = Vec::new();
        for (i, (pid, name, cpu)) in entries.iter().enumerate() {
            let start = buf.len();
            let name_bytes: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let entry_len = ENTRY_SIZE + name_bytes.len() + 8;
            buf.resize(start + entry_len, 0);
            let put = |buf: &mut Vec<u8>, off: usize, bytes: &[u8]| {
                buf[start + off..start + off + bytes.len()].copy_from_slice(bytes)
            };
            let next = if i + 1 == entries.len() {
                0
            } else {
                entry_len as u32
            };
            put(&mut buf, NEXT_ENTRY_OFFSET, &next.to_le_bytes());
            put(&mut buf, NUMBER_OF_THREADS, &3u32.to_le_bytes());
            put(
                &mut buf,
                WORKING_SET_PRIVATE_SIZE,
                &(u64::from(*pid) * 1000).to_le_bytes(),
            );
            put(&mut buf, CREATE_TIME, &(u64::from(*pid) + 7).to_le_bytes());
            put(&mut buf, USER_TIME, &cpu.to_le_bytes());
            put(&mut buf, KERNEL_TIME, &1u64.to_le_bytes());
            put(
                &mut buf,
                IMAGE_NAME_LENGTH,
                &(name_bytes.len() as u16).to_le_bytes(),
            );
            let ptr = if name.is_empty() {
                0
            } else {
                (base + start + ENTRY_SIZE) as u64
            };
            put(&mut buf, IMAGE_NAME_BUFFER, &ptr.to_le_bytes());
            put(&mut buf, UNIQUE_PROCESS_ID, &u64::from(*pid).to_le_bytes());
            put(&mut buf, INHERITED_FROM_PROCESS_ID, &4u64.to_le_bytes());
            put(&mut buf, HANDLE_COUNT, &50u32.to_le_bytes());
            put(&mut buf, SESSION_ID, &1u32.to_le_bytes());
            put(&mut buf, WRITE_TRANSFER_COUNT, &2048u64.to_le_bytes());
            put(&mut buf, ENTRY_SIZE, &name_bytes);
        }
        buf
    }

    #[test]
    fn parses_every_entry_and_its_fields() {
        let base = 0x10_0000;
        let buf = fake_buffer(&[(0, "", 99), (4, "", 5), (1234, "chrome.exe", 10)], base);
        let ps = parse_processes(&buf, base);
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[0].name, "System Idle Process");
        assert_eq!(ps[1].name, "System");
        let chrome = &ps[2];
        assert_eq!(chrome.name, "chrome.exe");
        assert_eq!(chrome.pid, 1234);
        assert_eq!(chrome.parent_pid, 4);
        assert_eq!(chrome.create_time, 1241);
        assert_eq!(chrome.cpu_time, 11, "user plus kernel time");
        assert_eq!(chrome.private_working_set, 1_234_000);
        assert_eq!(chrome.io_write_bytes, 2048);
        assert_eq!(
            (chrome.threads, chrome.handles, chrome.session_id),
            (3, 50, 1)
        );
    }

    #[test]
    fn a_cut_off_buffer_gives_the_complete_entries_only() {
        let base = 0x10_0000;
        let buf = fake_buffer(&[(10, "a.exe", 1), (20, "b.exe", 2)], base);
        let cut = &buf[..buf.len() - 20];
        let ps = parse_processes(cut, base);
        assert_eq!(ps.iter().map(|p| p.pid).collect::<Vec<_>>(), [10]);
    }

    #[test]
    fn a_name_pointing_outside_the_buffer_skips_the_entry() {
        let base = 0x10_0000;
        let mut buf = fake_buffer(&[(10, "a.exe", 1)], base);
        buf[IMAGE_NAME_BUFFER..IMAGE_NAME_BUFFER + 8]
            .copy_from_slice(&0xdead_beefu64.to_le_bytes());
        assert!(parse_processes(&buf, base).is_empty());
    }

    #[test]
    fn a_next_offset_past_the_end_stops_the_walk() {
        let base = 0x10_0000;
        let mut buf = fake_buffer(&[(10, "a.exe", 1)], base);
        buf[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(parse_processes(&buf, base).len(), 1);
    }

    #[test]
    fn reads_the_real_process_list() {
        let mut buffer = Vec::new();
        let ps = read_processes(&mut buffer).expect("NtQuerySystemInformation works without admin");
        assert!(ps.len() > 20, "only {} processes", ps.len());
        assert!(ps.iter().any(|p| p.pid == 4 && p.name == "System"));
        let me = ps
            .iter()
            .find(|p| p.pid == std::process::id())
            .expect("this test process is listed");
        assert!(me.name.to_lowercase().ends_with(".exe"));
        assert!(me.threads >= 1 && me.private_working_set > 0);
    }
}
