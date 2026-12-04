//! Process sampling and first-frame timing shared by the three UI prototypes.
//!
//! Every prototype shows the same data: the busiest apps (processes grouped by image
//! name) and a 60-second trace of total CPU, sampled once per second. All parsing of the
//! `NtQuerySystemInformation` buffer is done with safe byte reads; the only `unsafe` code
//! is the Windows calls themselves.

use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::{FILETIME, STATUS_INFO_LENGTH_MISMATCH};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};

/// Seconds of CPU history kept for the trace.
pub const HISTORY: usize = 60;

/// One app: all processes that share an image name.
#[derive(Clone, Debug)]
pub struct AppRow {
    pub name: String,
    pub processes: u32,
    /// Share of all logical CPUs, 0 to 100.
    pub cpu: f32,
    /// Private working set in MB, the number Task Manager shows as "Memory".
    pub memory_mb: f32,
}

/// Fields read from one `SYSTEM_PROCESS_INFORMATION` entry.
struct RawProcess {
    pid: usize,
    name: String,
    cpu_time: u64,
    private_ws: u64,
}

pub struct Sampler {
    buffer: Vec<u8>,
    previous: HashMap<usize, u64>,
    previous_at: Instant,
    previous_system: Option<(u64, u64)>,
    cores: f32,
    /// Total CPU busy, 0 to 100, oldest first.
    pub cpu_history: VecDeque<f32>,
    pub apps: Vec<AppRow>,
    pub process_count: usize,
    pub total_cpu: f32,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        let mut sampler = Self {
            buffer: vec![0; 1 << 20],
            previous: HashMap::new(),
            previous_at: Instant::now(),
            previous_system: None,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()) as f32,
            cpu_history: VecDeque::from(vec![0.0; HISTORY]),
            apps: Vec::new(),
            process_count: 0,
            total_cpu: 0.0,
        };
        sampler.sample();
        sampler
    }

    /// Takes one sample. Call it once per second.
    pub fn sample(&mut self) {
        let elapsed_100ns = (self.previous_at.elapsed().as_nanos() / 100).max(1) as f32;
        self.previous_at = Instant::now();

        let processes = self.query_processes();
        self.process_count = processes.len();
        let mut groups: HashMap<String, AppRow> = HashMap::new();
        let mut next = HashMap::with_capacity(processes.len());
        for p in processes {
            let before = self.previous.get(&p.pid).copied().unwrap_or(p.cpu_time);
            let cpu =
                (p.cpu_time.saturating_sub(before)) as f32 / elapsed_100ns / self.cores * 100.0;
            next.insert(p.pid, p.cpu_time);
            let row = groups.entry(p.name.clone()).or_insert_with(|| AppRow {
                name: p.name,
                processes: 0,
                cpu: 0.0,
                memory_mb: 0.0,
            });
            row.processes += 1;
            row.cpu += cpu;
            row.memory_mb += p.private_ws as f32 / (1024.0 * 1024.0);
        }
        self.previous = next;
        let mut apps: Vec<AppRow> = groups.into_values().collect();
        apps.sort_by(|a, b| {
            b.cpu
                .total_cmp(&a.cpu)
                .then(b.memory_mb.total_cmp(&a.memory_mb))
        });
        apps.truncate(40);
        self.apps = apps;

        self.total_cpu = self.system_cpu();
        self.cpu_history.pop_front();
        self.cpu_history.push_back(self.total_cpu);
    }

    fn system_cpu(&mut self) -> f32 {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: the three pointers are to live local FILETIME values that outlive the call.
        let ok = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
        if ok.is_err() {
            return 0.0;
        }
        // Kernel time includes idle time.
        let total = filetime(kernel) + filetime(user);
        let busy = total - filetime(idle);
        let result = match self.previous_system {
            Some((t, b)) if total > t => (busy - b) as f32 / (total - t) as f32 * 100.0,
            _ => 0.0,
        };
        self.previous_system = Some((total, busy));
        result.clamp(0.0, 100.0)
    }

    fn query_processes(&mut self) -> Vec<RawProcess> {
        loop {
            let mut needed = 0u32;
            // SAFETY: the buffer pointer and its length describe `self.buffer`, which stays
            // alive and unmoved during the call; `needed` is a live local.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.buffer.as_mut_ptr().cast(),
                    self.buffer.len() as u32,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                self.buffer.resize(needed as usize + 64 * 1024, 0);
                continue;
            }
            if status.is_err() {
                return Vec::new();
            }
            return parse_processes(&self.buffer);
        }
    }
}

// Offsets in a 64-bit SYSTEM_PROCESS_INFORMATION entry.
const NEXT_ENTRY: usize = 0x00;
const WORKING_SET_PRIVATE: usize = 0x08;
const USER_TIME: usize = 0x28;
const KERNEL_TIME: usize = 0x30;
const IMAGE_NAME_LENGTH: usize = 0x38;
const IMAGE_NAME_BUFFER: usize = 0x40;
const PROCESS_ID: usize = 0x50;

fn read_u16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn read_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn read_u64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Walks the linked entries in the buffer. Every read is bounds-checked.
fn parse_processes(buf: &[u8]) -> Vec<RawProcess> {
    let base = buf.as_ptr() as usize;
    let mut out = Vec::with_capacity(400);
    let mut at = 0usize;
    loop {
        let entry = || -> Option<RawProcess> {
            let pid = read_u64(buf, at + PROCESS_ID)? as usize;
            let len = read_u16(buf, at + IMAGE_NAME_LENGTH)? as usize;
            let ptr = read_u64(buf, at + IMAGE_NAME_BUFFER)? as usize;
            // The name points back into the same buffer; turn it into an offset.
            let name = if ptr == 0 || len == 0 {
                if pid == 0 {
                    "System Idle Process".into()
                } else {
                    "System".into()
                }
            } else {
                let start = ptr.checked_sub(base)?;
                let units: Vec<u16> = buf
                    .get(start..start + len)?
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            };
            Some(RawProcess {
                pid,
                name,
                cpu_time: read_u64(buf, at + USER_TIME)? + read_u64(buf, at + KERNEL_TIME)?,
                private_ws: read_u64(buf, at + WORKING_SET_PRIVATE)?,
            })
        };
        if let Some(p) = entry() {
            if p.pid != 0 {
                out.push(p);
            }
        }
        match read_u32(buf, at + NEXT_ENTRY) {
            Some(0) | None => break,
            Some(next) => at += next as usize,
        }
    }
    out
}

fn filetime(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

static REPORTED: AtomicBool = AtomicBool::new(false);

/// Call after the first frame is on screen. When the `SEISMO_BENCH_OUT` environment
/// variable names a file, appends the time from process creation to now, in ms.
pub fn report_first_frame() {
    if REPORTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(path) = std::env::var_os("SEISMO_BENCH_OUT") else {
        return;
    };
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing, and the
    // four pointers are to live local FILETIME values.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok.is_err() {
        return;
    }
    // SAFETY: takes no arguments and only reads the system clock.
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    let ms = (filetime(now).saturating_sub(filetime(created))) as f64 / 10_000.0;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{ms:.1}");
    }
}

/// Formats memory like the mockup: "412 MB", "2,914 MB".
pub fn format_mb(mb: f32) -> String {
    if mb < 10.0 {
        return format!("{mb:.1} MB");
    }
    let n = mb.round() as u64;
    if n >= 1000 {
        format!("{},{:03} MB", n / 1000, n % 1000)
    } else {
        format!("{n} MB")
    }
}

/// The Seismograph palette, as 0xRRGGBB.
pub mod palette {
    pub const PAPER: u32 = 0xe9e6df;
    pub const SHEET: u32 = 0xf1efe9;
    pub const INK: u32 = 0x24231f;
    pub const INK_2: u32 = 0x57544c;
    pub const RULE_FINE: u32 = 0xdedad2;
    pub const RULE: u32 = 0xd0cbc1;
    pub const RULE_STRONG: u32 = 0xb3ac9f;
    pub const RED: u32 = 0xb0172d;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_real_processes() {
        let mut s = Sampler::new();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        s.sample();
        assert!(s.process_count > 20, "only {} processes", s.process_count);
        assert!(
            s.apps
                .iter()
                .any(|a| a.name.eq_ignore_ascii_case("svchost.exe") && a.processes > 1)
        );
        let total: f32 = s.apps.iter().map(|a| a.cpu).sum();
        assert!((0.0..=100.5).contains(&total), "cpu sum {total}");
        for a in s.apps.iter().take(5) {
            println!(
                "{:<32} {:>3} {:>6.1}% {:>10}",
                a.name,
                a.processes,
                a.cpu,
                format_mb(a.memory_mb)
            );
        }
        println!(
            "processes={} total_cpu={:.1}%",
            s.process_count, s.total_cpu
        );
    }

    #[test]
    fn formats_memory_like_the_mockup() {
        assert_eq!(format_mb(2914.2), "2,914 MB");
        assert_eq!(format_mb(412.0), "412 MB");
        assert_eq!(format_mb(0.1), "0.1 MB");
    }
}
