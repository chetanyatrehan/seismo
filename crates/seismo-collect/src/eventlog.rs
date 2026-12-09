//! Reads Windows event log records as XML, and the records that tell how long each start of
//! Windows took (see `seismo_core::boot`). Only logs a normal user may read are used.

use seismo_core::boot::{self, BootEvent};
use windows::Win32::System::EventLog::{
    EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
    EvtQueryTolerateQueryErrors, EvtRender, EvtRenderEventXml,
};
use windows::core::HSTRING;

/// An event log handle that closes itself.
struct Handle(EVT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from EvtQuery or EvtNext and is closed only here.
        let _ = unsafe { EvtClose(self.0) };
    }
}

/// Up to `max` records of `channel` that match the XPath `query`, newest first, as XML.
pub fn query(channel: &str, query: &str, max: usize) -> windows::core::Result<Vec<String>> {
    let (channel, query) = (HSTRING::from(channel), HSTRING::from(query));
    let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0 | EvtQueryTolerateQueryErrors.0;
    // SAFETY: both strings live until the call returns; the result is owned by `Handle`.
    let results = Handle(unsafe { EvtQuery(None, &channel, &query, flags) }?);
    let mut out = Vec::new();
    let mut batch = [0isize; 64];
    let mut buffer: Vec<u16> = vec![0; 4096];
    while out.len() < max {
        let mut returned = 0u32;
        // SAFETY: `batch` holds 64 slots for handles; `returned` is a live local. A failure
        // here means there are no more records (or none came within 5 seconds).
        if unsafe { EvtNext(results.0, &mut batch, 5_000, 0, &mut returned) }.is_err() {
            break;
        }
        let records: Vec<Handle> = batch[..returned as usize]
            .iter()
            .map(|&h| Handle(EVT_HANDLE(h)))
            .collect();
        for record in &records {
            if out.len() >= max {
                break;
            }
            if let Some(xml) = render(record, &mut buffer) {
                out.push(xml);
            }
        }
    }
    Ok(out)
}

/// One record as XML. The buffer grows when a record does not fit.
fn render(record: &Handle, buffer: &mut Vec<u16>) -> Option<String> {
    for _ in 0..2 {
        let (mut used, mut count) = (0u32, 0u32);
        let size = (buffer.len() * 2) as u32;
        // SAFETY: `buffer` holds `size` bytes for the UTF-16 XML; `used` and `count` are live
        // locals. Windows writes at most `size` bytes.
        let ok = unsafe {
            EvtRender(
                None,
                record.0,
                EvtRenderEventXml.0,
                size,
                Some(buffer.as_mut_ptr().cast()),
                &mut used,
                &mut count,
            )
        }
        .is_ok();
        if ok {
            // `used` counts bytes, including the terminating zero.
            let units = (used as usize / 2).saturating_sub(1).min(buffer.len());
            return Some(String::from_utf16_lossy(&buffer[..units]));
        }
        // Too small: `used` says how many bytes are needed. Grow once, within reason.
        let needed = used as usize / 2 + 1;
        if needed <= buffer.len() || needed > 1 << 20 {
            return None;
        }
        buffer.resize(needed, 0);
    }
    None
}

/// The milliseconds-since-1970 time as the XPath form Windows wants.
fn xpath_time(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let in_day = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000
    )
}

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The records that tell how long each start took, from `since` (milliseconds since
/// 1970) onwards, or all that the logs still hold. A log that cannot be read adds nothing.
pub fn boot_events(since: Option<i64>) -> Vec<BootEvent> {
    let after = since
        .map(|t| format!(" and TimeCreated[@SystemTime>='{}']", xpath_time(t)))
        .unwrap_or_default();
    let sources = [
        (
            "System",
            format!(
                "*[System[((Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=12) or (Provider[@Name='Microsoft-Windows-Kernel-Boot'] and (EventID=27 or EventID=30))){after}]]"
            ),
            1_000,
        ),
        (
            "Microsoft-Windows-Winlogon/Operational",
            format!("*[System[(EventID=1 or EventID=811){after}]]"),
            20_000,
        ),
        (
            "Microsoft-Windows-Shell-Core/Operational",
            format!(
                "*[System[(EventID=9649 or EventID=9707 or EventID=9708 or EventID=62408 or EventID=62409){after}]]"
            ),
            20_000,
        ),
    ];
    let mut events = Vec::new();
    for (channel, xpath, max) in sources {
        if let Ok(records) = query(channel, &xpath, max) {
            // The query reads newest first; oldest first keeps same-millisecond records in
            // the order Windows wrote them.
            events.extend(records.iter().rev().filter_map(|r| boot::event_from_xml(r)));
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xpath_times() {
        assert_eq!(xpath_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(xpath_time(1_796_792_921_716), "2026-12-09T05:08:41.716Z");
    }

    #[test]
    fn reads_the_starts_of_windows_from_the_system_log() {
        // Read-only. Every Windows PC that has started has Kernel-General event 12.
        let events = boot_events(None);
        let starts = events
            .iter()
            .filter(|e| matches!(e, BootEvent::KernelStart { .. }))
            .count();
        assert!(starts >= 1, "no starts found");
        let boots = boot::assemble(&events);
        assert!(!boots.is_empty());
        assert!(boots.windows(2).all(|w| w[0].start < w[1].start));
    }

    /// Prints the last starts of this PC, to compare with Event Viewer by hand:
    /// `cargo test -p seismo-collect print_recent_starts -- --ignored --nocapture`.
    #[test]
    #[ignore = "prints this PC's starts for a manual check"]
    fn print_recent_starts() {
        let boots = boot::assemble(&boot_events(None));
        for b in boots.iter().rev().take(3) {
            let s = |v: Option<i64>| {
                v.map_or("-".to_string(), |ms| format!("{:.1} s", ms as f64 / 1000.0))
            };
            println!(
                "{} {:?}: boot {}, waited {}, sign-in {}, apps {} ({} apps)",
                b.start,
                b.kind,
                s(b.boot_ms()),
                s(b.waited_ms()),
                s(b.sign_in_ms()),
                s(b.apps_ms()),
                b.apps.len()
            );
            for a in &b.apps {
                println!("    {:>6.1} s  {}", a.ms() as f64 / 1000.0, a.name);
            }
        }
    }

    #[test]
    fn a_log_that_does_not_exist_gives_nothing() {
        let r = query("Seismo-No-Such-Log/Operational", "*", 10);
        assert!(r.is_err() || r.is_ok_and(|v| v.is_empty()));
    }
}
