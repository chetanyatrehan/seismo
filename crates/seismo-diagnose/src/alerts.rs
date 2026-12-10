//! Alerts: a quiet notification when something keeps the PC busy for a while. Off by
//! default; each alert is shown at most once every 30 minutes for the same cause.

use std::collections::HashMap;

use crate::rules::{GPU_BUSY, SLOW_SPEED, SLOW_WHEN_BUSY, WindowsTask, size};
use crate::sample::{MINUTE, Millis, SECOND, Window, app_averages, average};

/// The same alert again only after this long.
pub const QUIET_FOR: Millis = 30 * MINUTE;

/// What the user chose in the Alerts page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlertSettings {
    pub on: bool,
    /// An app using `cpu_percent` or more of the CPU for `cpu_minutes`.
    pub cpu: bool,
    pub cpu_percent: f32,
    pub cpu_minutes: u32,
    /// Memory in use at `memory_percent` or more for a minute.
    pub memory: bool,
    pub memory_percent: f32,
    /// The GPU at 90% or more for 5 minutes.
    pub gpu: bool,
    /// The CPU slowed down while busy, for 30 seconds.
    pub slowed: bool,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            on: false,
            cpu: true,
            cpu_percent: 25.0,
            cpu_minutes: 5,
            memory: true,
            memory_percent: 90.0,
            gpu: true,
            slowed: true,
        }
    }
}

/// A notification to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// The cause, for the quiet period: for example `cpu:app:chrome.exe`.
    pub key: String,
    pub title: String,
    pub text: String,
}

/// Decides which alerts to show, and remembers when each was last shown.
#[derive(Default)]
pub struct Alerter {
    shown: HashMap<String, Millis>,
}

impl Alerter {
    /// The alerts to show now. Call once per sample.
    pub fn check(&mut self, w: &Window, s: &AlertSettings) -> Vec<Alert> {
        if !s.on {
            return Vec::new();
        }
        let Some(now) = w.latest().map(|l| l.time) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if s.cpu {
            let span = Millis::from(s.cpu_minutes.max(1)) * MINUTE;
            if let Some(last) = w.last(span) {
                for a in app_averages(&last)
                    .into_iter()
                    .filter(|a| a.cpu >= s.cpu_percent)
                {
                    let what = WindowsTask::of(&a.image, &a.title).map_or_else(
                        || "Ending it frees the CPU.".to_string(),
                        |_| "This is Windows' own work; it finishes on its own.".to_string(),
                    );
                    out.push(Alert {
                        key: format!("cpu:{}", a.id),
                        title: format!("{} is using a lot of CPU", a.title),
                        text: format!(
                            "{:.0}% of the CPU for {} minutes. {what}",
                            a.cpu, s.cpu_minutes
                        ),
                    });
                }
            }
        }
        if s.memory
            && let Some(last) = w.last(MINUTE)
            && let Some(latest) = w.latest()
        {
            let mem = average(&last, |x| x.memory_percent());
            if mem >= s.memory_percent {
                let top = latest.apps.iter().max_by_key(|a| a.memory);
                out.push(Alert {
                    key: "memory".into(),
                    title: format!("Memory is {mem:.0}% full"),
                    text: match top {
                        Some(a) => format!(
                            "{} holds the most ({}). Closing apps frees memory.",
                            a.title,
                            size(a.memory)
                        ),
                        None => "Closing apps frees memory.".into(),
                    },
                });
            }
        }
        if s.gpu
            && let Some(last) = w.last(5 * MINUTE)
        {
            let gpu = average(&last, |x| x.gpu);
            if gpu >= GPU_BUSY {
                let mut apps = app_averages(&last);
                apps.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
                let who = apps.first().filter(|a| a.gpu >= 1.0);
                out.push(Alert {
                    // One key for the GPU: the busiest app may change, the cause does not.
                    key: "gpu".into(),
                    title: format!("The GPU has been at {gpu:.0}% for 5 minutes"),
                    text: match who {
                        Some(a) => format!("{} uses the most of it.", a.title),
                        None => "Other apps may draw slowly meanwhile.".into(),
                    },
                });
            }
        }
        if s.slowed
            && let Some(last) = w.last(30 * SECOND)
            && let Some(latest) = w.latest()
        {
            let speeds: Vec<f32> = last.iter().filter_map(|x| x.cpu_speed).collect();
            let cpu = average(&last, |x| x.cpu);
            if !speeds.is_empty() {
                let speed = speeds.iter().sum::<f32>() / speeds.len() as f32;
                if speed < SLOW_SPEED && cpu >= SLOW_WHEN_BUSY {
                    out.push(Alert {
                        key: "slowed".into(),
                        title: format!("The CPU is running at {speed:.0}% of its normal speed"),
                        text: match (latest.power_known, latest.on_battery, latest.battery_saver) {
                            (true, true, _) => {
                                "Windows is saving battery. Plug in the charger for full speed."
                                    .into()
                            }
                            (true, false, true) => {
                                "Energy saver is on. Turn it off in Settings for full speed.".into()
                            }
                            (true, false, false) => {
                                "The PC may be too hot, or the power mode may limit it.".into()
                            }
                            (false, ..) => {
                                "Windows may be saving power, or the PC may be too hot.".into()
                            }
                        },
                    });
                }
            }
        }
        out.retain(|a| {
            let quiet = self
                .shown
                .get(&a.key)
                .is_some_and(|&t| now - t < QUIET_FOR && now >= t);
            !quiet
        });
        for a in &out {
            self.shown.insert(a.key.clone(), now);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::{AppUse, Sample};

    const GB: u64 = 1_073_741_824;

    fn sample(time: Millis, hog: f32, memory_used: u64) -> Sample {
        Sample {
            time,
            cpu: 30.0,
            logical_cpus: 8,
            memory_used,
            memory_total: 16 * GB,
            commit_used: GB,
            commit_limit: 32 * GB,
            gpu: 0.0,
            cpu_speed: Some(100.0),
            power_known: true,
            uptime: 3_600_000,
            apps: vec![AppUse {
                id: "app:hog".into(),
                title: "Hog".into(),
                image: "hog.exe".into(),
                cpu: hog,
                memory: 2 * GB,
                gpu: 0.0,
                processes: 1,
            }],
            ..Default::default()
        }
    }

    fn feed(
        w: &mut Window,
        a: &mut Alerter,
        s: &AlertSettings,
        from: i64,
        seconds: i64,
        hog: f32,
    ) -> Vec<Alert> {
        let mut out = Vec::new();
        for t in from..from + seconds {
            w.push(sample(t * SECOND, hog, 8 * GB));
            out.extend(a.check(w, s));
        }
        out
    }

    fn on() -> AlertSettings {
        AlertSettings {
            on: true,
            ..AlertSettings::default()
        }
    }

    #[test]
    fn off_by_default() {
        let mut w = Window::default();
        let mut a = Alerter::default();
        let got = feed(&mut w, &mut a, &AlertSettings::default(), 0, 400, 90.0);
        assert!(got.is_empty());
    }

    #[test]
    fn an_app_over_the_threshold_alerts_once_then_stays_quiet() {
        let mut w = Window::default();
        let mut a = Alerter::default();
        let got = feed(&mut w, &mut a, &on(), 0, 9 * 60, 40.0);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].key, "cpu:app:hog");
        assert_eq!(got[0].title, "Hog is using a lot of CPU");
        assert!(got[0].text.starts_with("40% of the CPU for 5 minutes."));
        // After the quiet period it may alert again.
        let again = feed(&mut w, &mut a, &on(), 9 * 60, 30, 40.0);
        assert!(again.is_empty());
        let mut w2 = Window::default();
        for t in 0..400 {
            w2.push(sample(
                (QUIET_FOR / SECOND + 400 + t) * SECOND,
                40.0,
                8 * GB,
            ));
        }
        assert_eq!(a.check(&w2, &on()).len(), 1);
    }

    #[test]
    fn the_threshold_and_minutes_are_the_users() {
        let mut w = Window::default();
        let mut a = Alerter::default();
        let strict = AlertSettings {
            cpu_percent: 50.0,
            cpu_minutes: 2,
            ..on()
        };
        assert!(feed(&mut w, &mut a, &strict, 0, 200, 40.0).is_empty());
        let mut w = Window::default();
        let got = feed(&mut w, &mut a, &strict, 0, 130, 60.0);
        assert_eq!(got.len(), 1);
        assert!(got[0].text.contains("for 2 minutes"));
    }

    #[test]
    fn memory_alert_names_who_holds_the_most() {
        let mut w = Window::default();
        let mut a = Alerter::default();
        let mut got = Vec::new();
        for t in 0..70 {
            w.push(sample(t * SECOND, 0.0, 15 * GB));
            got.extend(a.check(&w, &on()));
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Memory is 94% full");
        assert!(got[0].text.starts_with("Hog holds the most (2.0 GB)"));
    }

    #[test]
    fn a_slowed_cpu_on_battery() {
        let mut w = Window::default();
        let mut a = Alerter::default();
        let mut got = Vec::new();
        for t in 0..40 {
            let mut s = sample(t * SECOND, 0.0, 8 * GB);
            s.cpu = 70.0;
            s.cpu_speed = Some(45.0);
            s.on_battery = true;
            w.push(s);
            got.extend(a.check(&w, &on()));
        }
        assert_eq!(got.len(), 1);
        assert!(got[0].text.contains("saving battery"));
    }
}
