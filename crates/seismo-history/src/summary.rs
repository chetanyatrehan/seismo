//! Minute summaries: averages, peaks and the busiest apps over each minute.

use std::collections::HashMap;

use crate::codec::{AppInfo, Totals};
use crate::tick::{AppSample, Tick, busiest};
use crate::time::{MINUTE, Millis, floor};

/// One minute, summarised.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// The start of the minute.
    pub time: Millis,
    /// How many one-second samples went into it.
    pub seconds: u16,
    pub average: Totals,
    pub peak: Totals,
    /// The busiest apps over the minute. CPU and GPU are averaged over the whole minute;
    /// an app missing from a sample counts as 0 there, because it was not among the
    /// busiest. Memory is averaged over the samples the app is in, and processes is the
    /// highest count.
    pub apps: Vec<AppSample>,
}

#[derive(Default)]
struct Usage {
    info: AppInfo,
    cpu: f64,
    gpu: f64,
    memory: f64,
    present: u32,
    processes: u16,
    /// When the app was first seen this minute, for a stable order.
    first: usize,
}

/// Adds up one-second samples and hands back a summary when a minute is over.
#[derive(Default)]
pub struct MinuteBuilder {
    minute: Option<Millis>,
    count: u32,
    cpu: f64,
    used: f64,
    total: f64,
    gpu: f64,
    peak: Totals,
    apps: HashMap<String, Usage>,
}

impl MinuteBuilder {
    /// Adds a sample. If it belongs to a later (or earlier) minute than the samples so far,
    /// returns the summary of those first.
    pub fn push(&mut self, tick: &Tick) -> Option<Summary> {
        let minute = floor(tick.time, MINUTE);
        let done = match self.minute {
            Some(m) if m != minute => self.finish(),
            _ => None,
        };
        self.minute = Some(minute);
        self.count += 1;
        let t = &tick.totals;
        self.cpu += f64::from(t.cpu);
        self.used += t.memory_used as f64;
        self.total += t.memory_total as f64;
        self.gpu += f64::from(t.gpu);
        self.peak.cpu = self.peak.cpu.max(t.cpu);
        self.peak.memory_used = self.peak.memory_used.max(t.memory_used);
        self.peak.memory_total = self.peak.memory_total.max(t.memory_total);
        self.peak.gpu = self.peak.gpu.max(t.gpu);
        for a in &tick.apps {
            let next = self.apps.len();
            let u = self.apps.entry(a.info.id.clone()).or_insert_with(|| Usage {
                first: next,
                ..Default::default()
            });
            // The latest names win: friendly names arrive a moment after start-up.
            if u.info != a.info {
                u.info = a.info.clone();
            }
            u.cpu += f64::from(a.cpu);
            u.gpu += f64::from(a.gpu);
            u.memory += a.memory as f64;
            u.present += 1;
            u.processes = u.processes.max(a.processes);
        }
        done
    }

    /// The summary of the minute so far, without ending it. For showing the minute that is
    /// still being recorded.
    pub fn current(&self) -> Option<Summary> {
        let minute = self.minute?;
        if self.count == 0 {
            return None;
        }
        let n = f64::from(self.count);
        let average = Totals {
            cpu: (self.cpu / n) as f32,
            memory_used: (self.used / n).round() as u64,
            memory_total: (self.total / n).round() as u64,
            gpu: (self.gpu / n) as f32,
        };
        let mut usage: Vec<&Usage> = self.apps.values().collect();
        usage.sort_by_key(|u| u.first);
        let apps: Vec<AppSample> = usage
            .iter()
            .map(|u| AppSample {
                info: u.info.clone(),
                cpu: (u.cpu / n) as f32,
                gpu: (u.gpu / n) as f32,
                memory: (u.memory / f64::from(u.present.max(1))).round() as u64,
                processes: u.processes,
            })
            .collect();
        let keep = busiest(&apps, |a| a.cpu, |a| a.memory, |a| a.gpu);
        Some(Summary {
            time: minute,
            seconds: u16::try_from(self.count).unwrap_or(u16::MAX),
            average,
            peak: self.peak,
            apps: keep.into_iter().map(|i| apps[i].clone()).collect(),
        })
    }

    /// Ends the minute and returns its summary, if it had any samples.
    pub fn finish(&mut self) -> Option<Summary> {
        let summary = self.current();
        *self = Self::default();
        summary
    }

    /// The start of the minute being added up, if any.
    pub fn minute(&self) -> Option<Millis> {
        self.minute
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, cpu: f32, memory: u64) -> AppSample {
        AppSample {
            info: AppInfo {
                id: id.into(),
                title: id.into(),
                image: id.into(),
                path: None,
            },
            cpu,
            memory,
            gpu: 0.0,
            processes: 1,
        }
    }

    fn tick(time: Millis, cpu: f32, apps: Vec<AppSample>) -> Tick {
        Tick {
            time,
            totals: Totals {
                cpu,
                memory_used: 100,
                memory_total: 200,
                gpu: 0.0,
            },
            apps,
        }
    }

    #[test]
    fn averages_and_peaks_over_a_minute() {
        let mut b = MinuteBuilder::default();
        let start = 10 * MINUTE;
        assert!(
            b.push(&tick(start, 10.0, vec![app("a", 30.0, 1000)]))
                .is_none()
        );
        assert!(
            b.push(&tick(start + 1_000, 30.0, vec![app("b", 6.0, 500)]))
                .is_none()
        );
        assert!(
            b.push(&tick(start + 59_999, 20.0, vec![app("a", 0.0, 3000)]))
                .is_none()
        );
        let s = b
            .push(&tick(start + MINUTE, 99.0, vec![]))
            .expect("minute ended");
        assert_eq!(s.time, start);
        assert_eq!(s.seconds, 3);
        assert_eq!(s.average.cpu, 20.0);
        assert_eq!(s.peak.cpu, 30.0);
        assert_eq!(s.average.memory_used, 100);
        let a = s.apps.iter().find(|x| x.info.id == "a").unwrap();
        // CPU over the whole minute (30 + 0, and 0 for the sample it is missing from).
        assert_eq!(a.cpu, 10.0);
        // Memory over the samples it is in.
        assert_eq!(a.memory, 2000);
        let bb = s.apps.iter().find(|x| x.info.id == "b").unwrap();
        assert_eq!(bb.cpu, 2.0);
        // The next minute has begun with the last sample.
        assert_eq!(b.minute(), Some(start + MINUTE));
        assert_eq!(b.finish().unwrap().seconds, 1);
        assert!(b.finish().is_none());
    }

    #[test]
    fn the_latest_names_win() {
        let mut b = MinuteBuilder::default();
        b.push(&tick(0, 1.0, vec![app("a", 1.0, 1)]));
        let mut renamed = app("a", 1.0, 1);
        renamed.info.title = "Friendly".into();
        b.push(&tick(1_000, 1.0, vec![renamed]));
        assert_eq!(b.current().unwrap().apps[0].info.title, "Friendly");
    }

    #[test]
    fn keeps_at_most_twenty_apps() {
        let mut b = MinuteBuilder::default();
        for second in 0..60 {
            let apps = (0..20)
                .map(|i| app(&format!("app{}", second * 20 + i), 1.0, 10))
                .collect();
            b.push(&tick(i64::from(second) * 1_000, 5.0, apps));
        }
        assert!(b.finish().unwrap().apps.len() <= 20);
    }

    #[test]
    fn going_back_in_time_also_ends_the_minute() {
        let mut b = MinuteBuilder::default();
        b.push(&tick(5 * MINUTE, 1.0, vec![]));
        let s = b.push(&tick(2 * MINUTE, 1.0, vec![])).unwrap();
        assert_eq!(s.time, 5 * MINUTE);
    }
}
