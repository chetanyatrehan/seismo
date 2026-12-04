//! One process as the collector reads it, and a whole snapshot of the system.

/// A Windows process ID. Windows reuses IDs, so a process is identified by its ID together
/// with its creation time (see [`ProcessKey`]).
pub type Pid = u32;

/// Identifies one process for its whole life. Two processes can have the same [`Pid`] one
/// after the other, but never the same ID and creation time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessKey {
    pub pid: Pid,
    /// Creation time as a Windows FILETIME: 100-nanosecond intervals since 1601-01-01 UTC.
    pub create_time: u64,
}

/// What the collector reads about one process in one sample. Counters are totals since the
/// process started; rates come from comparing two samples (see [`crate::rate`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessSample {
    pub pid: Pid,
    pub parent_pid: Pid,
    /// Image name, for example `chrome.exe`. Some system processes have no file name, such
    /// as `System` or `Memory Compression`.
    pub name: String,
    /// See [`ProcessKey::create_time`].
    pub create_time: u64,
    /// Kernel plus user CPU time, in 100-nanosecond units.
    pub cpu_time: u64,
    /// Private working set in bytes: the number Task Manager shows as "Memory".
    pub private_working_set: u64,
    /// Bytes read, written and transferred in other ways. These count all I/O, including
    /// network and device I/O, not only disk.
    pub io_read_bytes: u64,
    pub io_write_bytes: u64,
    pub io_other_bytes: u64,
    pub threads: u32,
    pub handles: u32,
    /// Session 0 holds services and system processes; signed-in users have 1 and up.
    pub session_id: u32,
}

impl ProcessSample {
    pub fn key(&self) -> ProcessKey {
        ProcessKey {
            pid: self.pid,
            create_time: self.create_time,
        }
    }
}

/// System-wide CPU times from `GetSystemTimes`, in 100-nanosecond units. Kernel time
/// includes idle time, as Windows reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

/// Everything read in one sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// A monotonic clock reading in 100-nanosecond units. Only differences between two
    /// snapshots are meaningful.
    pub taken_at: u64,
    pub processes: Vec<ProcessSample>,
    pub system: SystemTimes,
    /// Number of logical CPUs, so CPU percentages can be scaled to the whole machine.
    pub logical_cpus: u32,
    pub devices: DeviceSample,
}

/// Disk, GPU and network numbers for the whole machine, read at the same time as the
/// processes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceSample {
    /// Share of time any disk was busy, 0 to 100, like Task Manager's "Active time".
    pub disk_active_percent: f64,
    pub disk_read_per_sec: f64,
    pub disk_write_per_sec: f64,
    /// The busiest GPU engine's load, 0 to 100.
    pub gpu_percent: f64,
    /// The type of that engine, for example "3D".
    pub gpu_engine: String,
    /// Dedicated GPU memory in use, in bytes.
    pub gpu_dedicated_bytes: u64,
    /// GPU load per process, 0 to 100; processes that use no GPU are absent.
    pub gpu_by_pid: std::collections::HashMap<Pid, f64>,
    /// Bytes per second received and sent by the network adapters.
    pub network_received_per_sec: f64,
    pub network_sent_per_sec: f64,
}
