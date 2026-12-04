//! The `Collector`: one object the app keeps and asks for a snapshot once per second.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use seismo_core::group::Labels;
use seismo_core::process::{ProcessKey, Snapshot};

use crate::devices::DeviceMonitor;
use crate::{desktop, details, processes, services, system};

/// How often the list of running services is read again. Services rarely change, and
/// reading them costs more than a process sample.
const SERVICES_EVERY: Duration = Duration::from_secs(10);

pub struct Collector {
    buffer: Vec<u8>,
    started: Instant,
    logical_cpus: u32,
    windows_dir: String,
    labels: Labels,
    /// Image names already looked up for a friendly name, found or not.
    described: HashSet<String>,
    services_read_at: Option<Instant>,
    /// Processes whose exe path was already looked up, found or not.
    path_tried: HashSet<ProcessKey>,
    devices: DeviceMonitor,
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector {
    pub fn new() -> Self {
        Self {
            buffer: Vec::new(),
            started: Instant::now(),
            logical_cpus: std::thread::available_parallelism().map_or(1, |n| n.get()) as u32,
            windows_dir: system::windows_dir(),
            labels: Labels {
                windows_dir: system::windows_dir(),
                ..Labels::default()
            },
            described: HashSet::new(),
            services_read_at: None,
            path_tried: HashSet::new(),
            devices: DeviceMonitor::start(Duration::from_secs(1)),
        }
    }

    /// Reads every process and the system CPU times. Cheap enough to call once per second.
    pub fn sample(&mut self) -> windows::core::Result<Snapshot> {
        let processes = processes::read_processes(&mut self.buffer)?;
        let system = system::system_times()?;
        Ok(Snapshot {
            taken_at: (self.started.elapsed().as_nanos() / 100) as u64,
            processes,
            system,
            logical_cpus: self.logical_cpus,
            devices: self.devices.latest(),
        })
    }

    /// Updates the names used to label rows: services (every 10 seconds) and friendly app
    /// names (once per new image name). The first call opens one process per app, so the
    /// app should call it after its first frame, not before.
    pub fn refresh_labels(&mut self, snapshot: &Snapshot) -> &Labels {
        if self
            .services_read_at
            .is_none_or(|t| t.elapsed() >= SERVICES_EVERY)
        {
            if let Ok(map) = services::services_by_pid() {
                self.labels.services = map;
            }
            self.services_read_at = Some(Instant::now());
        }

        self.labels.windowed = desktop::windowed_pids();

        // Exe paths, read once per process. Processes that cannot be opened are remembered
        // too, so they are not tried again every second.
        let alive: HashSet<ProcessKey> = snapshot.processes.iter().map(|p| p.key()).collect();
        self.labels.paths.retain(|k, _| alive.contains(k));
        self.path_tried.retain(|k| alive.contains(k));
        for p in &snapshot.processes {
            if p.pid == 0 || !self.path_tried.insert(p.key()) {
                continue;
            }
            if let Some(path) = details::exe_path(p.pid) {
                self.labels.paths.insert(p.key(), path);
            }
        }

        // Friendly names, read once per image name from the first exe path found.
        let mut first_path: HashMap<String, &str> = HashMap::new();
        for p in &snapshot.processes {
            if let Some(path) = self.labels.paths.get(&p.key()) {
                first_path
                    .entry(p.name.to_lowercase())
                    .or_insert(path.as_str());
            }
        }
        let mut found = Vec::new();
        for (name, path) in first_path {
            if name.ends_with(".exe") && !self.described.contains(&name) {
                found.push((name, details::file_description(path)));
            }
        }
        for (name, text) in found {
            self.described.insert(name.clone());
            if let Some(text) = text {
                self.labels.descriptions.insert(name, text);
            }
        }
        &self.labels
    }

    pub fn labels(&self) -> &Labels {
        &self.labels
    }

    /// The Windows folder, used by the protection rules.
    pub fn windows_dir(&self) -> &str {
        &self.windows_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_core::group::group_processes;
    use seismo_core::rate::{process_rates, system_cpu_percent};

    #[test]
    fn two_samples_give_rates_and_labelled_rows() {
        let mut c = Collector::new();
        let a = c.sample().unwrap();
        // Keep this thread busy so its CPU time grows between the samples.
        let until = Instant::now() + Duration::from_millis(300);
        let mut spin = 0u64;
        while Instant::now() < until {
            spin = spin.wrapping_add(1);
        }
        let b = c.sample().unwrap();
        assert!(spin > 0 && b.taken_at > a.taken_at);

        let rates = process_rates(&a, &b);
        let me = b
            .processes
            .iter()
            .find(|p| p.pid == std::process::id())
            .unwrap();
        assert!(
            rates[&me.key()].cpu_percent > 0.0,
            "the busy test process used CPU"
        );
        assert!((0.0..=100.0).contains(&system_cpu_percent(a.system, b.system)));

        let labels = c.refresh_labels(&b).clone();
        assert!(!labels.services.is_empty());
        let rows = group_processes(&b.processes, &rates, &labels);
        assert!(
            rows.iter().any(|r| r.title.starts_with("Service Host: ")),
            "svchost rows are named after services"
        );
    }
}
