//! "Why is my PC slow?" and the alerts: feeds each second's sample to the rules, shows
//! their report, and keeps the list of alerts shown.

use std::rc::Rc;

use seismo_core::group::AppGroup;
use seismo_diagnose::{
    AlertSettings, Alerter, AppUse, BROWSERS, Report, Sample, Severity, Window, WindowsTask,
};
use seismo_history::Event;
use seismo_history::busiest;
use slint::{ModelRc, VecModel};

use crate::ui::{AlertLogData, CheckData, EarlierData, FindingAppData, FindingData, MainWindow};

/// What the rules need from the live view's latest sample.
pub struct Inputs<'a> {
    pub time: i64,
    pub groups: &'a [AppGroup],
    pub cpu: f32,
    pub logical_cpus: u32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub commit_used: u64,
    pub commit_limit: u64,
    pub gpu: f32,
    pub cpu_speed: Option<f64>,
    pub power: Option<seismo_collect::system::PowerStatus>,
    pub uptime: u64,
}

/// The sample the rules keep: the busiest apps, plus browsers and Windows' background
/// work, which the rules look for by name.
pub fn sample(i: &Inputs<'_>) -> Sample {
    let mut picked = busiest(
        i.groups,
        |g| g.cpu_percent as f32,
        |g| g.memory,
        |g| g.gpu_percent as f32,
    );
    for (n, g) in i.groups.iter().enumerate() {
        let image = g.image_name.to_lowercase();
        let watched =
            BROWSERS.contains(&image.as_str()) || WindowsTask::of(&image, &g.title).is_some();
        if watched && !picked.contains(&n) {
            picked.push(n);
        }
    }
    Sample {
        time: i.time,
        cpu: i.cpu,
        logical_cpus: i.logical_cpus,
        memory_used: i.memory_used,
        memory_total: i.memory_total,
        commit_used: i.commit_used,
        commit_limit: i.commit_limit,
        gpu: i.gpu,
        cpu_speed: i.cpu_speed.map(|s| s as f32),
        on_battery: i.power.is_some_and(|p| p.on_battery),
        battery_saver: i.power.is_some_and(|p| p.battery_saver),
        uptime: i64::try_from(i.uptime).unwrap_or(i64::MAX),
        apps: picked
            .into_iter()
            .map(|n| {
                let g = &i.groups[n];
                AppUse {
                    id: g.id.clone(),
                    title: g.title.clone(),
                    image: g.image_name.to_lowercase(),
                    cpu: g.cpu_percent as f32,
                    memory: g.memory,
                    gpu: g.gpu_percent as f32,
                    processes: u32::try_from(g.members.len()).unwrap_or(u32::MAX),
                }
            })
            .collect(),
    }
}

/// One alert that was shown, for the Alerts page.
struct Logged {
    time: i64,
    title: String,
    text: String,
}

/// The rules' window and the page models.
pub struct WhyPage {
    window: Window,
    alerter: Alerter,
    log: Vec<Logged>,
    /// What the page shows now, so it is only refilled when something changed.
    shown: Option<(Report, Vec<(i64, String)>)>,
    findings: Rc<VecModel<FindingData>>,
    checks: Rc<VecModel<CheckData>>,
    earlier: Rc<VecModel<EarlierData>>,
    alert_log: Rc<VecModel<AlertLogData>>,
    /// The events listed under "Earlier", for their buttons.
    listed: Vec<Event>,
}

/// At most this many alerts stay in the list.
const LOG_SIZE: usize = 50;

impl WhyPage {
    pub fn new() -> Self {
        Self {
            window: Window::default(),
            alerter: Alerter::default(),
            log: Vec::new(),
            shown: None,
            findings: Rc::new(VecModel::default()),
            checks: Rc::new(VecModel::default()),
            earlier: Rc::new(VecModel::default()),
            alert_log: Rc::new(VecModel::default()),
            listed: Vec::new(),
        }
    }

    pub fn bind(&self, ui: &MainWindow) {
        ui.set_why_findings(ModelRc::from(self.findings.clone()));
        ui.set_why_checks(ModelRc::from(self.checks.clone()));
        ui.set_why_earlier(ModelRc::from(self.earlier.clone()));
        ui.set_alert_log(ModelRc::from(self.alert_log.clone()));
    }

    /// Adds the latest sample and returns the alerts to show now.
    pub fn push(&mut self, s: Sample, settings: &AlertSettings) -> Vec<seismo_diagnose::Alert> {
        let time = s.time;
        self.window.push(s);
        let alerts = self.alerter.check(&self.window, settings);
        for a in &alerts {
            self.log.push(Logged {
                time,
                title: a.title.clone(),
                text: a.text.clone(),
            });
        }
        let extra = self.log.len().saturating_sub(LOG_SIZE);
        self.log.drain(..extra);
        alerts
    }

    /// The event under "Earlier" at `i`.
    pub fn earlier_event(&self, i: usize) -> Option<&Event> {
        self.listed.get(i)
    }

    /// Fills the page, if anything changed since it was last filled.
    pub fn render(
        &mut self,
        ui: &MainWindow,
        events: Vec<Event>,
        icons: &mut dyn FnMut(&str) -> Option<slint::Image>,
        paths: &dyn Fn(&str) -> Option<String>,
    ) {
        let report = seismo_diagnose::report(&self.window);
        let now = seismo_history::time::now();
        let day_ago = now - seismo_history::time::DAY;
        let mut events: Vec<Event> = events.into_iter().filter(|e| e.end >= day_ago).collect();
        events.reverse();
        let key: Vec<(i64, String)> = events
            .iter()
            .map(|e| (e.start, e.app_title.clone()))
            .collect();
        let now_local = now + crate::rewind_page::local_offset(now);
        let changed = self
            .shown
            .as_ref()
            .is_none_or(|(r, k)| *r != report || *k != key);
        ui.set_why_checked_at(
            crate::rewind::when(now_local, now_local, true)
                .trim_start_matches("Today ")
                .to_string()
                .into(),
        );
        if !changed {
            return;
        }
        let problems = report
            .findings
            .iter()
            .filter(|f| f.severity >= Severity::Warning)
            .count();
        let verdict = if self.window.is_empty() {
            "Collecting the first samples…".to_string()
        } else {
            match (problems, report.findings.len()) {
                (0, 0) => "Nothing is slowing your PC down right now.".into(),
                (0, n) => format!(
                    "Nothing is slowing your PC down right now. {n} thing{} worth knowing:",
                    if n == 1 { " is" } else { "s are" }
                ),
                (1, _) => "One thing is slowing your PC down:".into(),
                (n, _) => format!("{n} things are slowing your PC down:"),
            }
        };
        ui.set_why_verdict(verdict.into());
        ui.set_why_calm(problems == 0);
        self.findings.set_vec(
            report
                .findings
                .iter()
                .map(|f| {
                    let apps: Vec<FindingAppData> = f
                        .apps
                        .iter()
                        .map(|a| {
                            let icon = paths(&a.id).as_deref().and_then(&mut *icons);
                            FindingAppData {
                                id: a.id.clone().into(),
                                title: a.title.clone().into(),
                                value: a.value.clone().into(),
                                has_icon: icon.is_some(),
                                icon: icon.unwrap_or_default(),
                            }
                        })
                        .collect();
                    FindingData {
                        severity: match f.severity {
                            Severity::Info => 0,
                            Severity::Warning => 1,
                            Severity::Problem => 2,
                        },
                        title: f.title.clone().into(),
                        detail: f.detail.clone().into(),
                        apps: ModelRc::from(Rc::new(VecModel::from(apps))),
                    }
                })
                .collect::<Vec<_>>(),
        );
        self.checks.set_vec(
            report
                .checks
                .iter()
                .map(|c| CheckData {
                    label: c.label.into(),
                    value: c.value.clone().into(),
                    ok: c.ok,
                })
                .collect::<Vec<_>>(),
        );
        self.earlier.set_vec(
            events
                .iter()
                .map(|e| EarlierData {
                    when: crate::rewind::when(
                        e.start + crate::rewind_page::local_offset(e.start),
                        now_local,
                        false,
                    )
                    .into(),
                    title: crate::rewind::event_label(e).into(),
                    detail: if e.app_title.is_empty() {
                        "".into()
                    } else {
                        format!("· {}", e.app_title).into()
                    },
                    duration: crate::rewind::duration(e.end - e.start).into(),
                })
                .collect::<Vec<_>>(),
        );
        self.listed = events;
        self.shown = Some((report, key));
    }

    /// Fills the Alerts page's list.
    pub fn render_log(&self, ui: &MainWindow) {
        let now = seismo_history::time::now();
        let now_local = now + crate::rewind_page::local_offset(now);
        self.alert_log.set_vec(
            self.log
                .iter()
                .rev()
                .map(|l| AlertLogData {
                    when: crate::rewind::when(
                        l.time + crate::rewind_page::local_offset(l.time),
                        now_local,
                        false,
                    )
                    .into(),
                    title: l.title.clone().into(),
                    text: l.text.clone().into(),
                })
                .collect::<Vec<_>>(),
        );
        ui.set_alert_count(self.log.len() as i32);
    }

    /// Forgets what is shown, so the next render fills the page again (after the theme or
    /// icons changed, or the page was opened).
    pub fn invalidate(&mut self) {
        self.shown = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_core::group::{Member, Section};
    use seismo_core::process::ProcessKey;

    fn group(id: &str, image: &str, cpu: f64, memory: u64, processes: usize) -> AppGroup {
        AppGroup {
            id: id.into(),
            title: image.trim_end_matches(".exe").into(),
            subtitle: None,
            image_name: image.into(),
            members: (0..processes)
                .map(|i| Member {
                    key: ProcessKey {
                        pid: i as u32 + 1,
                        create_time: 1,
                    },
                    name: image.into(),
                    parent_pid: 0,
                    session_id: 1,
                    threads: 1,
                    handles: 1,
                    path: None,
                    cpu_percent: cpu / processes as f64,
                    memory: memory / processes as u64,
                    io_per_sec: 0.0,
                    gpu_percent: 0.0,
                })
                .collect(),
            cpu_percent: cpu,
            memory,
            io_per_sec: 0.0,
            gpu_percent: 0.0,
            section: Section::Background,
        }
    }

    #[test]
    fn watched_apps_are_kept_even_when_they_are_not_the_busiest() {
        let mut groups: Vec<AppGroup> = (0..40)
            .map(|i| {
                group(
                    &format!("app:busy{i}.exe"),
                    &format!("busy{i}.exe"),
                    10.0 + f64::from(i),
                    1 << 30,
                    1,
                )
            })
            .collect();
        groups.push(group("app:chrome.exe", "chrome.exe", 0.0, 1, 12));
        groups.push(group("app:TiWorker.exe", "TiWorker.exe", 0.5, 1, 1));
        let s = sample(&Inputs {
            time: 1,
            groups: &groups,
            cpu: 50.0,
            logical_cpus: 8,
            memory_used: 1,
            memory_total: 2,
            commit_used: 1,
            commit_limit: 2,
            gpu: 0.0,
            cpu_speed: Some(98.0),
            power: None,
            uptime: 5,
        });
        let images: Vec<&str> = s.apps.iter().map(|a| a.image.as_str()).collect();
        assert!(images.contains(&"chrome.exe"));
        assert!(
            images.contains(&"tiworker.exe"),
            "image names are lower case"
        );
        assert_eq!(
            s.apps
                .iter()
                .find(|a| a.image == "chrome.exe")
                .unwrap()
                .processes,
            12
        );
        assert!(s.apps.len() <= 22);
        assert_eq!(s.cpu_speed, Some(98.0));
    }
}
