//! Turns two snapshots into rates: CPU percentages and bytes per second.
//!
//! Windows gives running totals (CPU time used since the process started, bytes read since
//! it started). A rate is the difference between two samples divided by the time between
//! them.

use std::collections::HashMap;

use crate::process::{ProcessKey, Snapshot, SystemTimes};

/// Rates for one process between two snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessRates {
    /// Share of the whole machine, 0 to 100. A process that keeps one of 12 logical CPUs
    /// busy uses about 8.3%, the same scale as Task Manager.
    pub cpu_percent: f64,
    pub io_read_per_sec: f64,
    pub io_write_per_sec: f64,
    pub io_other_per_sec: f64,
    /// The busiest GPU engine this process uses, 0 to 100.
    pub gpu_percent: f64,
}

/// Rates for every process in `current`, keyed by process. A process that is not in
/// `previous` started between the two samples; its rates are zero until the next sample.
pub fn process_rates(previous: &Snapshot, current: &Snapshot) -> HashMap<ProcessKey, ProcessRates> {
    let elapsed = current.taken_at.saturating_sub(previous.taken_at);
    let mut out = HashMap::with_capacity(current.processes.len());
    if elapsed == 0 {
        return out;
    }
    let seconds = elapsed as f64 / 10_000_000.0;
    let cpus = f64::from(current.logical_cpus.max(1));
    let before: HashMap<ProcessKey, _> = previous.processes.iter().map(|p| (p.key(), p)).collect();

    for p in &current.processes {
        let rates = match before.get(&p.key()) {
            Some(old) => ProcessRates {
                cpu_percent: (p.cpu_time.saturating_sub(old.cpu_time) as f64
                    / elapsed as f64
                    / cpus
                    * 100.0)
                    .clamp(0.0, 100.0),
                io_read_per_sec: p.io_read_bytes.saturating_sub(old.io_read_bytes) as f64 / seconds,
                io_write_per_sec: p.io_write_bytes.saturating_sub(old.io_write_bytes) as f64
                    / seconds,
                io_other_per_sec: p.io_other_bytes.saturating_sub(old.io_other_bytes) as f64
                    / seconds,
                gpu_percent: current
                    .devices
                    .gpu_by_pid
                    .get(&p.pid)
                    .copied()
                    .unwrap_or(0.0),
            },
            None => ProcessRates::default(),
        };
        out.insert(p.key(), rates);
    }
    out
}

/// Whole-machine CPU busy percentage between two readings of `GetSystemTimes`.
pub fn system_cpu_percent(previous: SystemTimes, current: SystemTimes) -> f64 {
    // Kernel time includes idle time, so total = kernel + user, and busy = total - idle.
    let total = (current.kernel + current.user).saturating_sub(previous.kernel + previous.user);
    let idle = current.idle.saturating_sub(previous.idle);
    if total == 0 {
        return 0.0;
    }
    (total.saturating_sub(idle) as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ProcessSample;

    const SECOND: u64 = 10_000_000;

    fn sample(pid: u32, create_time: u64, cpu_time: u64, read: u64) -> ProcessSample {
        ProcessSample {
            pid,
            create_time,
            cpu_time,
            io_read_bytes: read,
            name: "a.exe".into(),
            ..Default::default()
        }
    }

    fn snapshot(taken_at: u64, processes: Vec<ProcessSample>) -> Snapshot {
        Snapshot {
            taken_at,
            processes,
            logical_cpus: 4,
            ..Default::default()
        }
    }

    #[test]
    fn one_busy_core_out_of_four_is_25_percent() {
        let a = snapshot(0, vec![sample(10, 1, 0, 0)]);
        let b = snapshot(SECOND, vec![sample(10, 1, SECOND, 0)]);
        let r = process_rates(&a, &b)[&ProcessKey {
            pid: 10,
            create_time: 1,
        }];
        assert!((r.cpu_percent - 25.0).abs() < 1e-9);
    }

    #[test]
    fn bytes_per_second_use_the_real_interval() {
        let a = snapshot(0, vec![sample(10, 1, 0, 1_000)]);
        let b = snapshot(2 * SECOND, vec![sample(10, 1, 0, 5_000)]);
        let r = process_rates(&a, &b)[&ProcessKey {
            pid: 10,
            create_time: 1,
        }];
        assert!((r.io_read_per_sec - 2_000.0).abs() < 1e-9);
    }

    #[test]
    fn a_reused_pid_is_treated_as_a_new_process() {
        // PID 10 exited and a new process got the same ID: its CPU time must not be
        // compared with the old process's.
        let a = snapshot(0, vec![sample(10, 1, 50 * SECOND, 0)]);
        let b = snapshot(SECOND, vec![sample(10, 2, SECOND / 2, 0)]);
        let rates = process_rates(&a, &b);
        assert_eq!(
            rates[&ProcessKey {
                pid: 10,
                create_time: 2
            }],
            ProcessRates::default()
        );
    }

    #[test]
    fn same_timestamp_gives_no_rates_instead_of_dividing_by_zero() {
        let a = snapshot(5, vec![sample(10, 1, 0, 0)]);
        assert!(process_rates(&a, &a).is_empty());
    }

    #[test]
    fn gpu_load_comes_from_the_current_sample() {
        let a = snapshot(0, vec![sample(10, 1, 0, 0)]);
        let mut b = snapshot(SECOND, vec![sample(10, 1, 0, 0)]);
        b.devices.gpu_by_pid.insert(10, 37.5);
        assert_eq!(
            process_rates(&a, &b)[&ProcessKey {
                pid: 10,
                create_time: 1
            }]
                .gpu_percent,
            37.5
        );
    }

    #[test]
    fn system_cpu_counts_idle_inside_kernel_time() {
        let a = SystemTimes {
            idle: 0,
            kernel: 0,
            user: 0,
        };
        // 4 s of CPU time in total, 3 s of it idle: 25% busy.
        let b = SystemTimes {
            idle: 3 * SECOND,
            kernel: 3 * SECOND,
            user: SECOND,
        };
        assert!((system_cpu_percent(a, b) - 25.0).abs() < 1e-9);
    }
}
