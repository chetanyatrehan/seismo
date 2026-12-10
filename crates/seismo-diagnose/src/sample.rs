//! What the rules look at: one sample per second, kept for the last 10 minutes.

use std::collections::VecDeque;

/// Milliseconds since 1970 UTC.
pub type Millis = i64;

pub const SECOND: Millis = 1_000;
pub const MINUTE: Millis = 60 * SECOND;

/// How far back the rules look.
pub const KEEP: Millis = 10 * MINUTE;
/// Samples further apart than this mean the PC slept or Seismo was not sampling; older
/// samples are dropped, so no average spans the gap.
pub const GAP: Millis = 30 * SECOND;

/// One app in a sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppUse {
    /// The live view's row ID, for example `app:chrome.exe`.
    pub id: String,
    pub title: String,
    /// The exe name in lower case, for example `chrome.exe`; matched against known names.
    pub image: String,
    /// CPU use, 0 to 100, as a share of all logical CPUs.
    pub cpu: f32,
    /// Private memory in bytes.
    pub memory: u64,
    /// GPU use, 0 to 100.
    pub gpu: f32,
    pub processes: u32,
}

/// The whole PC at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// When it was taken, in milliseconds on a clock that never goes back (not the wall
    /// clock, which can be changed or corrected).
    pub time: Millis,
    /// CPU use of all logical CPUs, 0 to 100.
    pub cpu: f32,
    pub logical_cpus: u32,
    pub memory_used: u64,
    pub memory_total: u64,
    /// Committed memory and its limit (RAM plus the page file).
    pub commit_used: u64,
    pub commit_limit: u64,
    /// The busiest GPU engine, 0 to 100.
    pub gpu: f32,
    /// The CPU's speed as a share of its normal (base) speed: over 100 with turbo. `None`
    /// when the counter cannot be read.
    pub cpu_speed: Option<f32>,
    /// Whether Windows said where the power comes from.
    pub power_known: bool,
    pub on_battery: bool,
    /// Battery saver (Windows 10) or energy saver (Windows 11), which can be on while
    /// plugged in too.
    pub battery_saver: bool,
    /// How long since Windows last restarted. With Fast Startup, "Shut down" does not
    /// restart Windows, so this keeps counting across it.
    pub uptime: Millis,
    /// The busiest apps, and the apps the rules watch by name.
    pub apps: Vec<AppUse>,
}

impl Sample {
    pub fn memory_percent(&self) -> f32 {
        percent(self.memory_used, self.memory_total)
    }

    pub fn commit_percent(&self) -> f32 {
        percent(self.commit_used, self.commit_limit)
    }
}

fn percent(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64 * 100.0) as f32
    }
}

/// The last 10 minutes of samples, oldest first.
#[derive(Clone, Debug, Default)]
pub struct Window {
    samples: VecDeque<Sample>,
}

impl Window {
    /// Adds a sample. A sample that is not newer than the last one, or that comes after a
    /// gap, starts the window again.
    pub fn push(&mut self, s: Sample) {
        if let Some(last) = self.samples.back()
            && (s.time <= last.time || s.time - last.time > GAP)
        {
            self.samples.clear();
        }
        let oldest = s.time - KEEP;
        self.samples.push_back(s);
        while self.samples.front().is_some_and(|f| f.time < oldest) {
            self.samples.pop_front();
        }
    }

    pub fn latest(&self) -> Option<&Sample> {
        self.samples.back()
    }

    /// The samples of the last `span`, if the window reaches back that far (within 10%):
    /// a rule about "the last 5 minutes" says nothing after 2 minutes of samples.
    pub fn last(&self, span: Millis) -> Option<Vec<&Sample>> {
        let latest = self.samples.back()?.time;
        let first = self.samples.front()?.time;
        if latest - first < span * 9 / 10 {
            return None;
        }
        Some(
            self.samples
                .iter()
                .filter(|s| s.time > latest - span)
                .collect(),
        )
    }

    /// How far back the window reaches.
    pub fn span(&self) -> Millis {
        match (self.samples.front(), self.samples.back()) {
            (Some(f), Some(l)) => l.time - f.time,
            _ => 0,
        }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// The average of `f` over `samples`.
pub fn average(samples: &[&Sample], f: impl Fn(&Sample) -> f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.iter().map(|s| f64::from(f(s))).sum::<f64>() as f32 / samples.len() as f32
}

/// Each app's average CPU, memory and GPU over `samples`, with its latest names. An app
/// missing from a sample counts as 0 CPU and GPU there (it was not among the busiest).
pub fn app_averages(samples: &[&Sample]) -> Vec<AppUse> {
    let mut out: Vec<(AppUse, f64, f64, u128, u32)> = Vec::new();
    for s in samples {
        for a in &s.apps {
            match out.iter_mut().find(|(u, ..)| u.id == a.id) {
                Some((u, cpu, gpu, mem, n)) => {
                    u.title.clone_from(&a.title);
                    u.processes = a.processes;
                    *cpu += f64::from(a.cpu);
                    *gpu += f64::from(a.gpu);
                    *mem += u128::from(a.memory);
                    *n += 1;
                }
                None => out.push((
                    a.clone(),
                    f64::from(a.cpu),
                    f64::from(a.gpu),
                    u128::from(a.memory),
                    1,
                )),
            }
        }
    }
    let n = samples.len().max(1) as f64;
    out.into_iter()
        .map(|(mut u, cpu, gpu, mem, present)| {
            u.cpu = (cpu / n) as f32;
            u.gpu = (gpu / n) as f32;
            u.memory = (mem / u128::from(present.max(1))) as u64;
            u
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Sample {
        Sample {
            time: seconds * SECOND,
            ..Default::default()
        }
    }

    #[test]
    fn keeps_ten_minutes_and_restarts_after_a_gap() {
        let mut w = Window::default();
        for s in 0..700 {
            w.push(at(s));
        }
        assert_eq!(w.span(), KEEP);
        assert!(w.last(5 * MINUTE).is_some());
        // The PC slept: the next sample starts a new window.
        w.push(at(2_000));
        assert_eq!(w.len(), 1);
        assert!(w.last(30 * SECOND).is_none());
        // A sample from the past (the clock went back) too.
        w.push(at(2_001));
        w.push(at(1_500));
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn a_span_needs_samples_reaching_back_that_far() {
        let mut w = Window::default();
        for s in 0..120 {
            w.push(at(s));
        }
        assert!(w.last(5 * MINUTE).is_none());
        let last = w.last(MINUTE).unwrap();
        assert_eq!(last.len(), 60);
    }

    #[test]
    fn app_averages_count_missing_samples_as_idle() {
        let app = |cpu: f32, memory: u64| AppUse {
            id: "app:a".into(),
            title: "A".into(),
            image: "a.exe".into(),
            cpu,
            memory,
            gpu: 0.0,
            processes: 1,
        };
        let s1 = Sample {
            apps: vec![app(40.0, 100)],
            ..at(1)
        };
        let s2 = Sample {
            apps: vec![app(20.0, 300)],
            ..at(2)
        };
        let s3 = at(3);
        let avg = app_averages(&[&s1, &s2, &s3]);
        assert_eq!(avg[0].cpu, 20.0);
        assert_eq!(avg[0].memory, 200);
        assert_eq!(average(&[&s1, &s2], |s| s.time as f32), 1_500.0);
        assert_eq!(average(&[], |_| 1.0), 0.0);
    }

    #[test]
    fn percentages() {
        let s = Sample {
            memory_used: 3,
            memory_total: 4,
            commit_used: 1,
            commit_limit: 0,
            ..Default::default()
        };
        assert_eq!(s.memory_percent(), 75.0);
        assert_eq!(s.commit_percent(), 0.0);
    }
}
