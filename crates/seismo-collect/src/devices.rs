//! Disk and GPU numbers from the Windows performance counters, plus the network totals.
//! Everything here works without admin rights.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use seismo_core::process::{DeviceSample, Pid};

use crate::network::{NetworkTotals, network_totals};
use crate::pdh::{CounterId, Query};

/// The counters Seismo reads every sample.
pub struct Devices {
    query: Option<Query>,
    disk_idle: Option<CounterId>,
    disk_read: Option<CounterId>,
    disk_write: Option<CounterId>,
    gpu_engine: Option<CounterId>,
    gpu_memory: Option<CounterId>,
    /// The previous network totals and when they were read, for the rates.
    network: Option<(NetworkTotals, Instant)>,
}

impl Default for Devices {
    fn default() -> Self {
        Self::new()
    }
}

impl Devices {
    /// Opens the counters. A PC without a counter (for example no GPU driver counters) just
    /// reports zero for it.
    pub fn new() -> Self {
        let mut query = Query::new();
        let mut add = |path: &str| query.as_mut().and_then(|q| q.add(path));
        let disk_idle = add(r"\PhysicalDisk(_Total)\% Idle Time");
        let disk_read = add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec");
        let disk_write = add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec");
        let gpu_engine = add(r"\GPU Engine(*)\Utilization Percentage");
        let gpu_memory = add(r"\GPU Adapter Memory(*)\Dedicated Usage");
        if let Some(q) = &query {
            // Rate counters need a first reading to compare the next one with.
            q.collect();
        }
        Self {
            query,
            disk_idle,
            disk_read,
            disk_write,
            gpu_engine,
            gpu_memory,
            network: None,
        }
    }

    pub fn sample(&mut self) -> DeviceSample {
        let mut out = DeviceSample::default();
        if let Some(net) = network_totals() {
            let now = Instant::now();
            if let Some((before, at)) = self.network {
                let seconds = now.duration_since(at).as_secs_f64();
                if seconds > 0.0 {
                    // A total that went down (an adapter was removed) gives 0, not a
                    // negative rate.
                    out.network_received_per_sec =
                        net.received.saturating_sub(before.received) as f64 / seconds;
                    out.network_sent_per_sec =
                        net.sent.saturating_sub(before.sent) as f64 / seconds;
                }
            }
            self.network = Some((net, now));
        }
        let Some(q) = self.query.as_mut() else {
            return out;
        };
        if !q.collect() {
            return out;
        }
        let mut first =
            |id: Option<CounterId>| id.and_then(|id| q.values(id).first().map(|(_, v)| *v));
        if let Some(idle) = first(self.disk_idle) {
            out.disk_active_percent = (100.0 - idle).clamp(0.0, 100.0);
        }
        out.disk_read_per_sec = first(self.disk_read).unwrap_or(0.0).max(0.0);
        out.disk_write_per_sec = first(self.disk_write).unwrap_or(0.0).max(0.0);
        if let Some(id) = self.gpu_engine {
            let gpu = gpu_from_engines(&q.values(id));
            out.gpu_percent = gpu.total;
            out.gpu_engine = gpu.busiest_engine;
            out.gpu_by_pid = gpu.by_pid;
        }
        if let Some(id) = self.gpu_memory {
            out.gpu_dedicated_bytes = q.values(id).iter().map(|(_, v)| v.max(0.0) as u64).sum();
        }
        out
    }
}

/// Reads the device counters on a background thread. Opening the counters takes about
/// 300 ms, and a reading a few ms, so neither may happen on the UI thread or before the
/// first frame. The thread keeps the latest reading; `latest` returns a copy of it.
pub struct DeviceMonitor {
    latest: Arc<Mutex<DeviceSample>>,
    stop: Arc<AtomicBool>,
}

impl DeviceMonitor {
    /// Starts the thread; readings follow about once per `every`.
    pub fn start(every: Duration) -> Self {
        let latest = Arc::new(Mutex::new(DeviceSample::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (out, quit) = (latest.clone(), stop.clone());
        let spawned = std::thread::Builder::new()
            .name("seismo-devices".into())
            .spawn(move || {
                // Created on this thread: the PDH handles never leave it.
                let mut devices = Devices::new();
                while !quit.load(Ordering::Relaxed) {
                    let sample = devices.sample();
                    if let Ok(mut slot) = out.lock() {
                        *slot = sample;
                    }
                    std::thread::sleep(every);
                }
            });
        if spawned.is_err() {
            // Without the thread the numbers simply stay at zero.
            stop.store(true, Ordering::Relaxed);
        }
        Self { latest, stop }
    }

    pub fn latest(&self) -> DeviceSample {
        self.latest.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for DeviceMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// GPU use worked out from the per-engine counters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuUse {
    /// The busiest engine's load, 0 to 100, the number Task Manager shows as "GPU".
    pub total: f64,
    /// The type of the busiest engine, for example "3D" or "VideoDecode".
    pub busiest_engine: String,
    /// Per process: the load of the busiest engine it uses.
    pub by_pid: HashMap<Pid, f64>,
}

/// Instance names look like `pid_1234_luid_0x0_0xD1F2_phys_0_eng_0_engtype_3D`: one
/// counter per process per engine. An engine's load is the sum over processes; the GPU's
/// load is its busiest engine; a process's load is the busiest engine it uses.
pub fn gpu_from_engines(items: &[(String, f64)]) -> GpuUse {
    let mut engines: HashMap<String, (f64, String)> = HashMap::new();
    let mut by_pid: HashMap<Pid, f64> = HashMap::new();
    for (name, value) in items {
        let Some((pid, engine, kind)) = parse_engine(name) else {
            continue;
        };
        let value = value.max(0.0);
        let entry = engines
            .entry(engine.to_string())
            .or_insert((0.0, kind.to_string()));
        entry.0 += value;
        let p = by_pid.entry(pid).or_insert(0.0);
        *p = p.max(value);
    }
    let busiest = engines.values().max_by(|a, b| a.0.total_cmp(&b.0));
    GpuUse {
        total: busiest.map_or(0.0, |e| e.0.min(100.0)),
        busiest_engine: busiest
            .filter(|e| e.0 > 0.0)
            .map(|e| e.1.clone())
            .unwrap_or_default(),
        by_pid: by_pid
            .into_iter()
            .filter(|(_, v)| *v > 0.0)
            .map(|(k, v)| (k, v.min(100.0)))
            .collect(),
    }
}

/// Splits an instance name into (pid, engine key without the pid, engine type).
fn parse_engine(name: &str) -> Option<(Pid, &str, &str)> {
    let rest = name.strip_prefix("pid_")?;
    let (pid, engine) = rest.split_once('_')?;
    let (_, kind) = engine.rsplit_once("engtype_")?;
    Some((pid.parse().ok()?, engine, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, v: f64) -> (String, f64) {
        (name.to_string(), v)
    }

    #[test]
    fn the_busiest_engine_sets_the_total_and_each_process_gets_its_busiest_engine() {
        let items = vec![
            item("pid_100_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 30.0),
            item("pid_200_luid_0x0_0x1_phys_0_eng_0_engtype_3D", 15.0),
            item(
                "pid_200_luid_0x0_0x1_phys_0_eng_3_engtype_VideoDecode",
                20.0,
            ),
            item("pid_300_luid_0x0_0x1_phys_0_eng_5_engtype_Copy", 0.0),
            item("not a gpu engine", 99.0),
        ];
        let g = gpu_from_engines(&items);
        assert_eq!(g.total, 45.0, "3D engine: 30 + 15");
        assert_eq!(g.busiest_engine, "3D");
        assert_eq!(g.by_pid[&100], 30.0);
        assert_eq!(g.by_pid[&200], 20.0, "its busiest engine is video decode");
        assert!(!g.by_pid.contains_key(&300), "idle processes are left out");
    }

    #[test]
    fn no_engines_means_an_idle_gpu() {
        let g = gpu_from_engines(&[]);
        assert_eq!(g.total, 0.0);
        assert!(g.busiest_engine.is_empty());
    }

    #[test]
    fn reads_the_real_counters() {
        let mut d = Devices::new();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let s = d.sample();
        assert!((0.0..=100.0).contains(&s.disk_active_percent));
        assert!((0.0..=100.0).contains(&s.gpu_percent));
    }
}
