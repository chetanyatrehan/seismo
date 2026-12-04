//! Which Windows services run in which process, from the Service Control Manager.
//!
//! Used to name each `svchost.exe` row after the services it hosts. Reading the list needs
//! no admin rights.

use std::collections::HashMap;

use seismo_core::group::Service;
use seismo_core::process::Pid;
use windows::Win32::Foundation::ERROR_MORE_DATA;
use windows::Win32::System::Services::{
    EnumServicesStatusExW, OpenSCManagerW, SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE,
    SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows::core::PCWSTR;

use crate::bytes::{u32_at, u64_at, utf16z_at_pointer};
use crate::handle::ServiceManagerHandle;

// Layout of ENUM_SERVICE_STATUS_PROCESSW on 64-bit Windows: two string pointers, then a
// SERVICE_STATUS_PROCESS of nine u32 values; 56 bytes with padding.
const SERVICE_NAME_PTR: usize = 0;
const DISPLAY_NAME_PTR: usize = 8;
const PROCESS_ID: usize = 16 + 7 * 4;
const ENTRY_SIZE: usize = 56;

/// Running services, grouped by the PID of the process that hosts them.
pub fn services_by_pid() -> windows::core::Result<HashMap<Pid, Vec<Service>>> {
    // SAFETY: null machine and database names mean "this PC, the active database". The
    // returned handle is owned by the wrapper, which closes it.
    let manager = ServiceManagerHandle(unsafe {
        OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ENUMERATE_SERVICE)?
    });

    let mut buffer = vec![0u8; 64 * 1024];
    let mut count = 0u32;
    loop {
        let mut needed = 0u32;
        let mut resume = 0u32;
        // SAFETY: `buffer` is a live, unaliased byte slice that Windows fills up to its
        // length; `needed`, `count` and `resume` are live locals; the manager handle is
        // open for the whole call.
        let result = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(&mut buffer),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        };
        match result {
            Ok(()) => break,
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => {
                buffer.resize(buffer.len() + needed as usize + 4096, 0)
            }
            Err(e) => return Err(e),
        }
    }
    Ok(parse_services(
        &buffer,
        buffer.as_ptr() as usize,
        count as usize,
    ))
}

/// Parses `count` entries. `base` is the address of `buf[0]`; the names are pointers into
/// the same buffer.
pub fn parse_services(buf: &[u8], base: usize, count: usize) -> HashMap<Pid, Vec<Service>> {
    let mut out: HashMap<Pid, Vec<Service>> = HashMap::new();
    for i in 0..count {
        let at = i * ENTRY_SIZE;
        let entry = || -> Option<(Pid, Service)> {
            let pid = u32_at(buf, at + PROCESS_ID)?;
            let name = utf16z_at_pointer(buf, base, u64_at(buf, at + SERVICE_NAME_PTR)?)?;
            let display_name = utf16z_at_pointer(buf, base, u64_at(buf, at + DISPLAY_NAME_PTR)?)?;
            Some((pid, Service { name, display_name }))
        };
        if let Some((pid, service)) = entry()
            && pid != 0
        {
            out.entry(pid).or_default().push(service);
        }
    }
    for list in out.values_mut() {
        list.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_groups_by_process() {
        let base = 0x20_0000;
        let entries = [
            (700u32, "wuauserv", "Windows Update"),
            (800, "Dhcp", "DHCP Client"),
            (800, "EventLog", "Windows Event Log"),
        ];
        let mut buf = vec![0u8; entries.len() * ENTRY_SIZE];
        for (i, (pid, name, display)) in entries.iter().enumerate() {
            let at = i * ENTRY_SIZE;
            for (field, text) in [(SERVICE_NAME_PTR, *name), (DISPLAY_NAME_PTR, *display)] {
                let ptr = (base + buf.len()) as u64;
                buf.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                buf.extend([0, 0]);
                buf[at + field..at + field + 8].copy_from_slice(&ptr.to_le_bytes());
            }
            buf[at + PROCESS_ID..at + PROCESS_ID + 4].copy_from_slice(&pid.to_le_bytes());
        }
        let map = parse_services(&buf, base, entries.len());
        assert_eq!(map[&700][0].display_name, "Windows Update");
        let names: Vec<_> = map[&800].iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Dhcp", "EventLog"]);
    }

    #[test]
    fn reads_the_real_service_list() {
        let map = services_by_pid().expect("listing services needs no admin");
        let all: Vec<&Service> = map.values().flatten().collect();
        assert!(all.len() > 20, "only {} running services", all.len());
        assert!(
            all.iter().any(|s| s.name.eq_ignore_ascii_case("EventLog")),
            "the event log service always runs"
        );
    }
}
