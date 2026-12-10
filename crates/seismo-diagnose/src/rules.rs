//! The rules behind "Why is my PC slow?". Each looks at the window of recent samples and
//! may give a finding; each also gives a check line. The rules and their thresholds are
//! listed in `docs/decisions/0004-why-slow-and-alerts.md`.

use crate::sample::{AppUse, MINUTE, Millis, SECOND, Sample, Window, app_averages, average};

/// How serious a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Worth knowing; usually passes on its own.
    Info,
    /// Slows the PC down.
    Warning,
    /// Slows the PC down a lot.
    Problem,
}

/// Which rule a finding comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    CpuBusy,
    AppCpu,
    MemoryFull,
    CommitFull,
    Browser,
    CpuSlowed,
    GpuBusy,
    WindowsBusy,
    JustStarted,
}

/// An app named in a finding, with the number that matters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRef {
    pub id: String,
    pub title: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    pub severity: Severity,
    /// One plain sentence.
    pub title: String,
    /// What it means and what helps.
    pub detail: String,
    pub apps: Vec<AppRef>,
}

/// One line of "What Seismo checked".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub label: &'static str,
    pub value: String,
    pub ok: bool,
    /// Not enough samples yet to say: shown without a mark.
    pub pending: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Most serious first.
    pub findings: Vec<Finding>,
    pub checks: Vec<Check>,
}

/// Thresholds, as in the decision record.
pub const CPU_BUSY: f32 = 80.0;
pub const CPU_VERY_BUSY: f32 = 95.0;
pub const APP_CPU: f32 = 20.0;
pub const MEMORY_FULL: f32 = 85.0;
pub const MEMORY_VERY_FULL: f32 = 92.0;
pub const COMMIT_FULL: f32 = 90.0;
pub const BROWSER_PROCESSES: u32 = 30;
pub const BROWSER_MEMORY: f32 = 25.0;
pub const SLOW_SPEED: f32 = 70.0;
pub const SLOW_WHEN_BUSY: f32 = 40.0;
pub const GPU_BUSY: f32 = 90.0;
pub const WINDOWS_TASK: f32 = 10.0;
pub const JUST_STARTED: Millis = 3 * MINUTE;

const SHORT: Millis = 30 * SECOND;
const LONG: Millis = 5 * MINUTE;

/// Browsers, by exe name.
pub const BROWSERS: [&str; 6] = [
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
];

/// Windows' own background work, by exe name: what it is and what the user should know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsTask {
    Update,
    Defender,
    Search,
    Compatibility,
    DotNet,
}

impl WindowsTask {
    pub fn of(image: &str, title: &str) -> Option<WindowsTask> {
        Some(match image {
            "tiworker.exe"
            | "trustedinstaller.exe"
            | "mousocoreworker.exe"
            | "wuauclt.exe"
            | "usoclient.exe" => WindowsTask::Update,
            "msmpeng.exe" | "mpdefendercoreservice.exe" | "nissrv.exe" => WindowsTask::Defender,
            "searchindexer.exe" | "searchprotocolhost.exe" | "searchfilterhost.exe" => {
                WindowsTask::Search
            }
            "compattelrunner.exe" => WindowsTask::Compatibility,
            "mscorsvw.exe" | "ngen.exe" | "ngentask.exe" => WindowsTask::DotNet,
            "svchost.exe"
                if title.contains("Windows Update") || title.contains("Update Orchestrator") =>
            {
                WindowsTask::Update
            }
            _ => return None,
        })
    }

    fn what(self) -> (&'static str, &'static str) {
        match self {
            WindowsTask::Update => (
                "Windows Update is installing updates",
                "It finishes on its own. If Windows asks for a restart afterwards, restarting lets it complete.",
            ),
            WindowsTask::Defender => (
                "Microsoft Defender is scanning files",
                "Scans run in the background and slow down when you use the PC. They finish on their own.",
            ),
            WindowsTask::Search => (
                "Windows Search is indexing files",
                "Indexing pauses while you use the PC and finishes on its own.",
            ),
            WindowsTask::Compatibility => (
                "Windows is checking app compatibility",
                "This collects information for Windows updates and finishes on its own.",
            ),
            WindowsTask::DotNet => (
                "Microsoft .NET is optimising apps after an update",
                "This happens once after an update and finishes on its own.",
            ),
        }
    }
}

/// Runs every rule over the window.
pub fn report(w: &Window) -> Report {
    let mut r = Report::default();
    let Some(latest) = w.latest() else {
        return r;
    };
    cpu_busy(w, &mut r);
    app_cpu(w, &mut r);
    memory(latest, &mut r);
    browsers(latest, &mut r);
    cpu_slowed(w, latest, &mut r);
    gpu_busy(w, &mut r);
    windows_busy(w, &mut r);
    just_started(latest, &mut r);
    merge_causes(&mut r);
    r.findings.sort_by_key(|f| std::cmp::Reverse(f.severity));
    r
}

/// One cause is one finding: an app the "CPU busy" finding names gets no second card, a
/// commit limit near full is told on the memory card, and a browser is only something to
/// know when the memory card already names what holds memory.
fn merge_causes(r: &mut Report) {
    let busy: Vec<String> = r
        .findings
        .iter()
        .filter(|f| f.rule == Rule::CpuBusy)
        .flat_map(|f| f.apps.iter().map(|a| a.id.clone()))
        .collect();
    r.findings
        .retain(|f| !(f.rule == Rule::AppCpu && f.apps.iter().all(|a| busy.contains(&a.id))));
    let commit = r.findings.iter().position(|f| f.rule == Rule::CommitFull);
    let memory = r.findings.iter().position(|f| f.rule == Rule::MemoryFull);
    if let (Some(c), Some(m)) = (commit, memory) {
        let commit = r.findings.remove(c);
        let m = if c < m { m - 1 } else { m };
        let card = &mut r.findings[m];
        card.severity = card.severity.max(commit.severity);
        card.detail = format!("{} {}", commit.title, card.detail);
    }
    if r.findings.iter().any(|f| f.rule == Rule::MemoryFull) {
        for f in r.findings.iter_mut().filter(|f| f.rule == Rule::Browser) {
            f.severity = Severity::Info;
        }
    }
}

fn app_ref(a: &AppUse, value: String) -> AppRef {
    AppRef {
        id: a.id.clone(),
        title: a.title.clone(),
        value,
    }
}

/// "3.1 GB" or "640 MB".
pub fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    }
}

/// "45 minutes", "1 hour 20 minutes", "3 days".
pub fn uptime_words(ms: Millis) -> String {
    let minutes = ms.max(0) / MINUTE;
    let plural = |n: i64, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    match minutes {
        0..60 => plural(minutes, "minute"),
        60..1440 => match minutes % 60 {
            0 => plural(minutes / 60, "hour"),
            m => format!("{} {}", plural(minutes / 60, "hour"), plural(m, "minute")),
        },
        _ => plural(minutes / 1440, "day"),
    }
}

fn cpu_busy(w: &Window, r: &mut Report) {
    let Some(last) = w.last(SHORT) else {
        r.checks.push(collecting("CPU"));
        return;
    };
    let cpu = average(&last, |s| s.cpu);
    r.checks.push(Check {
        label: "CPU",
        value: format!("{cpu:.0}% over the last 30 seconds"),
        ok: cpu < CPU_BUSY,
        pending: false,
    });
    if cpu < CPU_BUSY {
        return;
    }
    let mut apps = app_averages(&last);
    apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    r.findings.push(Finding {
        rule: Rule::CpuBusy,
        severity: if cpu >= CPU_VERY_BUSY {
            Severity::Problem
        } else {
            Severity::Warning
        },
        title: format!("Your CPU is busy: {cpu:.0}% for the last 30 seconds."),
        detail: "Everything else waits for the CPU. These apps use the most of it; ending one you do not need frees it at once.".into(),
        apps: apps
            .iter()
            .filter(|a| a.cpu >= 1.0)
            .take(3)
            .map(|a| app_ref(a, format!("{:.0}%", a.cpu)))
            .collect(),
    });
}

fn app_cpu(w: &Window, r: &mut Report) {
    let Some(last) = w.last(LONG) else {
        r.checks.push(collecting("Busiest app over 5 minutes"));
        return;
    };
    let mut apps = app_averages(&last);
    apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    let cores = w.latest().map_or(0, |s| s.logical_cpus);
    r.checks.push(Check {
        label: "Busiest app over 5 minutes",
        value: apps
            .first()
            .map_or("none".into(), |a| format!("{} {:.0}%", a.title, a.cpu)),
        ok: apps.first().is_none_or(|a| a.cpu < APP_CPU),
        pending: false,
    });
    for a in apps.iter().filter(|a| a.cpu >= APP_CPU) {
        // Windows' own work is explained by its own rule.
        if WindowsTask::of(&a.image, &a.title).is_some() {
            continue;
        }
        let cores_used = f64::from(a.cpu) / 100.0 * f64::from(cores);
        r.findings.push(Finding {
            rule: Rule::AppCpu,
            severity: Severity::Warning,
            title: format!("{} has used {:.0}% of the CPU for 5 minutes.", a.title, a.cpu),
            detail: if cores > 0 {
                format!(
                    "That keeps about {cores_used:.1} of your {cores} CPU threads busy all the time. If you are not using it, ending it or closing what it is working on frees the CPU."
                )
            } else {
                "If you are not using it, ending it or closing what it is working on frees the CPU.".into()
            },
            apps: vec![app_ref(a, format!("{:.0}%", a.cpu))],
        });
    }
}

fn memory(latest: &Sample, r: &mut Report) {
    let mem = latest.memory_percent();
    let commit = latest.commit_percent();
    r.checks.push(Check {
        label: "Memory",
        value: format!(
            "{mem:.0}% in use ({} of {}) · committed {commit:.0}% of the limit",
            size(latest.memory_used),
            size(latest.memory_total)
        ),
        ok: mem < MEMORY_FULL && commit < COMMIT_FULL,
        pending: false,
    });
    let mut top: Vec<&AppUse> = latest.apps.iter().collect();
    top.sort_by_key(|a| std::cmp::Reverse(a.memory));
    let holders: Vec<AppRef> = top
        .iter()
        .take(3)
        .map(|a| app_ref(a, size(a.memory)))
        .collect();
    if mem >= MEMORY_FULL {
        r.findings.push(Finding {
            rule: Rule::MemoryFull,
            severity: if mem >= MEMORY_VERY_FULL {
                Severity::Problem
            } else {
                Severity::Warning
            },
            title: format!(
                "Memory is {mem:.0}% full ({} of {}).",
                size(latest.memory_used),
                size(latest.memory_total)
            ),
            detail: "When memory is full, Windows moves data to the disk and everything slows down. These apps hold the most; closing one frees its memory at once.".into(),
            apps: holders.clone(),
        });
    }
    if commit >= COMMIT_FULL {
        r.findings.push(Finding {
            rule: Rule::CommitFull,
            severity: Severity::Problem,
            title: format!(
                "Windows is close to its memory limit: {} of {} committed.",
                size(latest.commit_used),
                size(latest.commit_limit)
            ),
            detail: "Apps may fail to open or close unexpectedly when the limit is reached. Closing apps helps; a larger page file raises the limit.".into(),
            apps: holders,
        });
    }
}

fn browsers(latest: &Sample, r: &mut Report) {
    for a in latest
        .apps
        .iter()
        .filter(|a| BROWSERS.contains(&a.image.as_str()))
    {
        let share = if latest.memory_total == 0 {
            0.0
        } else {
            (a.memory as f64 / latest.memory_total as f64 * 100.0) as f32
        };
        if a.processes < BROWSER_PROCESSES && share < BROWSER_MEMORY {
            continue;
        }
        r.findings.push(Finding {
            rule: Rule::Browser,
            severity: if share >= 35.0 {
                Severity::Warning
            } else {
                Severity::Info
            },
            title: format!(
                "{} runs {} processes and holds {} ({share:.0}% of memory).",
                a.title,
                a.processes,
                size(a.memory)
            ),
            detail: "Each tab, extension and helper of a browser is its own process. Closing tabs you do not need frees memory at once.".into(),
            apps: vec![app_ref(a, size(a.memory))],
        });
    }
}

/// Where the power comes from, in words.
fn power_words(s: &Sample) -> &'static str {
    match (s.power_known, s.on_battery, s.battery_saver) {
        (false, ..) => "power source unknown",
        (true, true, true) => "on battery, battery saver on",
        (true, true, false) => "on battery",
        (true, false, true) => "plugged in, energy saver on",
        (true, false, false) => "plugged in",
    }
}

fn cpu_slowed(w: &Window, latest: &Sample, r: &mut Report) {
    let power = power_words(latest);
    let Some(last) = w.last(SHORT) else {
        r.checks.push(collecting("CPU speed"));
        return;
    };
    let speeds: Vec<f32> = last.iter().filter_map(|s| s.cpu_speed).collect();
    if speeds.is_empty() {
        r.checks.push(Check {
            label: "CPU speed",
            value: format!("not available · {power}"),
            ok: true,
            pending: false,
        });
        return;
    }
    let speed = speeds.iter().sum::<f32>() / speeds.len() as f32;
    let cpu = average(&last, |s| s.cpu);
    let slowed = speed < SLOW_SPEED && cpu >= SLOW_WHEN_BUSY;
    r.checks.push(Check {
        label: "CPU speed",
        value: format!("{speed:.0}% of its normal speed · {power}"),
        ok: !slowed,
        pending: false,
    });
    if !slowed {
        return;
    }
    let (title, detail) = if !latest.power_known {
        (
            format!("The CPU is running at {speed:.0}% of its normal speed while it is busy."),
            "Windows may be saving power, or the PC may be too hot (keep its vents free). Seismo cannot read the temperature without admin rights.".to_string(),
        )
    } else if latest.battery_saver && latest.on_battery {
        (
            format!("Battery saver is slowing the CPU to {speed:.0}% of its normal speed."),
            "Turn battery saver off, or plug in the charger, for full speed.".to_string(),
        )
    } else if latest.battery_saver {
        (
            format!("Energy saver is slowing the CPU to {speed:.0}% of its normal speed."),
            "Turn energy saver off in Settings, System, Power & battery, for full speed."
                .to_string(),
        )
    } else if latest.on_battery {
        (
            format!("Windows is running the CPU at {speed:.0}% of its normal speed to save battery."),
            "Plug in the charger, or choose a faster power mode in Settings, System, Power & battery.".to_string(),
        )
    } else {
        (
            format!("The CPU is running at {speed:.0}% of its normal speed while it is busy."),
            "The PC may be too hot (keep its vents free), or the power mode may limit the CPU. Seismo cannot read the temperature without admin rights.".to_string(),
        )
    };
    r.findings.push(Finding {
        rule: Rule::CpuSlowed,
        severity: Severity::Warning,
        title,
        detail,
        apps: Vec::new(),
    });
}

fn gpu_busy(w: &Window, r: &mut Report) {
    let Some(last) = w.last(MINUTE) else {
        r.checks.push(collecting("GPU"));
        return;
    };
    let gpu = average(&last, |s| s.gpu);
    r.checks.push(Check {
        label: "GPU",
        value: format!("{gpu:.0}% over the last minute"),
        ok: gpu < GPU_BUSY,
        pending: false,
    });
    if gpu < GPU_BUSY {
        return;
    }
    let mut apps = app_averages(&last);
    apps.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
    r.findings.push(Finding {
        rule: Rule::GpuBusy,
        severity: Severity::Info,
        title: format!("The GPU is busy: {gpu:.0}% for the last minute."),
        detail: "Games and video editing use the whole GPU, which is expected. Other apps may draw slowly meanwhile.".into(),
        apps: apps
            .iter()
            .filter(|a| a.gpu >= 1.0)
            .take(2)
            .map(|a| app_ref(a, format!("{:.0}%", a.gpu)))
            .collect(),
    });
}

fn windows_busy(w: &Window, r: &mut Report) {
    let Some(last) = w.last(MINUTE) else {
        r.checks.push(collecting("Windows background work"));
        return;
    };
    let mut apps = app_averages(&last);
    apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    let mut kinds: Vec<(WindowsTask, f32, Vec<AppRef>)> = Vec::new();
    for a in &apps {
        let Some(kind) = WindowsTask::of(&a.image, &a.title) else {
            continue;
        };
        match kinds.iter_mut().find(|(k, ..)| *k == kind) {
            Some((_, cpu, refs)) => {
                *cpu += a.cpu;
                refs.push(app_ref(a, format!("{:.0}%", a.cpu)));
            }
            None => kinds.push((kind, a.cpu, vec![app_ref(a, format!("{:.0}%", a.cpu))])),
        }
    }
    let busy: Vec<_> = kinds
        .into_iter()
        .filter(|(_, cpu, _)| *cpu >= WINDOWS_TASK)
        .collect();
    r.checks.push(Check {
        label: "Windows background work",
        value: if busy.is_empty() {
            "none using much CPU".into()
        } else {
            busy.iter()
                .map(|(k, cpu, _)| format!("{} {cpu:.0}%", k.what().0))
                .collect::<Vec<_>>()
                .join(" · ")
        },
        ok: busy.is_empty(),
        pending: false,
    });
    for (kind, cpu, refs) in busy {
        let (what, detail) = kind.what();
        r.findings.push(Finding {
            rule: Rule::WindowsBusy,
            severity: if cpu >= 25.0 {
                Severity::Warning
            } else {
                Severity::Info
            },
            title: format!("{what} ({cpu:.0}% CPU)."),
            detail: detail.into(),
            apps: refs,
        });
    }
}

fn just_started(latest: &Sample, r: &mut Report) {
    r.checks.push(Check {
        label: "Since Windows last restarted",
        value: uptime_words(latest.uptime),
        ok: latest.uptime >= JUST_STARTED,
        pending: false,
    });
    if latest.uptime >= JUST_STARTED {
        return;
    }
    r.findings.push(Finding {
        rule: Rule::JustStarted,
        severity: Severity::Info,
        title: format!(
            "Windows restarted {} ago.",
            uptime_words(latest.uptime.max(MINUTE))
        ),
        detail:
            "Startup apps may still be loading. The Startup page shows which ones take longest."
                .into(),
        apps: Vec::new(),
    });
}

fn collecting(label: &'static str) -> Check {
    Check {
        label,
        value: "collecting samples…".into(),
        ok: true,
        pending: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Window;

    const GB: u64 = 1_073_741_824;

    fn app(id: &str, image: &str, cpu: f32, memory: u64) -> AppUse {
        AppUse {
            id: id.into(),
            title: id.trim_start_matches("app:").into(),
            image: image.into(),
            cpu,
            memory,
            gpu: 0.0,
            processes: 1,
        }
    }

    /// A calm PC: 10% CPU, 50% memory, plugged in at full speed, running for an hour.
    fn calm(time: Millis) -> Sample {
        Sample {
            time,
            cpu: 10.0,
            logical_cpus: 12,
            memory_used: 8 * GB,
            memory_total: 16 * GB,
            commit_used: 10 * GB,
            commit_limit: 20 * GB,
            gpu: 5.0,
            cpu_speed: Some(100.0),
            power_known: true,
            on_battery: false,
            battery_saver: false,
            uptime: 60 * MINUTE + time,
            apps: vec![app("app:editor", "editor.exe", 2.0, GB)],
        }
    }

    /// A window of `seconds` samples, each changed by `f`.
    fn window(seconds: i64, f: impl Fn(&mut Sample)) -> Window {
        let mut w = Window::default();
        for s in 0..seconds {
            let mut sample = calm(s * SECOND);
            f(&mut sample);
            w.push(sample);
        }
        w
    }

    fn rules(r: &Report) -> Vec<Rule> {
        r.findings.iter().map(|f| f.rule).collect()
    }

    #[test]
    fn a_calm_pc_has_no_findings_and_every_check_is_ok() {
        let r = report(&window(600, |_| {}));
        assert!(r.findings.is_empty(), "{:?}", r.findings);
        assert_eq!(r.checks.len(), 7);
        assert!(r.checks.iter().all(|c| c.ok), "{:?}", r.checks);
    }

    #[test]
    fn early_on_the_long_rules_are_still_collecting() {
        let r = report(&window(20, |_| {}));
        assert!(r.findings.is_empty());
        assert!(
            r.checks
                .iter()
                .any(|c| c.value == "collecting samples…" && c.pending)
        );
        assert!(report(&Window::default()).checks.is_empty());
    }

    #[test]
    fn a_busy_cpu_names_the_apps_that_use_it() {
        let r = report(&window(60, |s| {
            s.cpu = 96.0;
            s.apps.push(app("app:compiler", "rustc.exe", 70.0, GB));
            s.apps.push(app("app:browser", "chrome.exe", 15.0, GB));
        }));
        let f = &r.findings[0];
        assert_eq!(f.rule, Rule::CpuBusy);
        assert_eq!(f.severity, Severity::Problem);
        assert_eq!(f.apps[0].title, "compiler");
        assert_eq!(f.apps[0].value, "70%");
        assert!(!r.checks.iter().find(|c| c.label == "CPU").unwrap().ok);
    }

    #[test]
    fn an_app_holding_the_cpu_for_five_minutes() {
        let r = report(&window(310, |s| {
            s.apps.push(app("app:miner", "miner.exe", 30.0, GB));
        }));
        assert_eq!(rules(&r), vec![Rule::AppCpu]);
        let f = &r.findings[0];
        assert!(
            f.title.starts_with("miner has used 30% of the CPU"),
            "{}",
            f.title
        );
        assert!(
            f.detail.contains("3.6 of your 12 CPU threads"),
            "{}",
            f.detail
        );
        // The same app for only two minutes is not enough.
        let short = report(&window(120, |s| {
            s.apps.push(app("app:miner", "miner.exe", 30.0, GB))
        }));
        assert!(!rules(&short).contains(&Rule::AppCpu));
    }

    #[test]
    fn full_memory_and_commit() {
        let r = report(&window(10, |s| {
            s.memory_used = 15 * GB;
            s.commit_used = 19 * GB;
            s.apps.push(app("app:big", "big.exe", 0.0, 6 * GB));
        }));
        assert_eq!(rules(&r), vec![Rule::MemoryFull]);
        assert_eq!(r.findings[0].severity, Severity::Problem);
        assert_eq!(r.findings[0].apps[0].title, "big");
        assert_eq!(r.findings[0].apps[0].value, "6.0 GB");
        assert!(
            r.findings[0]
                .title
                .contains("94% full (15.0 GB of 16.0 GB)")
        );
    }

    #[test]
    fn browsers_with_many_processes_or_much_memory() {
        let r = report(&window(5, |s| {
            let mut b = app("app:chrome.exe", "chrome.exe", 3.0, 2 * GB);
            b.title = "Google Chrome".into();
            b.processes = 41;
            s.apps.push(b);
            let mut few = app("app:firefox.exe", "firefox.exe", 1.0, GB);
            few.processes = 8;
            s.apps.push(few);
        }));
        assert_eq!(rules(&r), vec![Rule::Browser]);
        assert!(
            r.findings[0]
                .title
                .starts_with("Google Chrome runs 41 processes")
        );
    }

    #[test]
    fn a_slowed_cpu_says_why() {
        let busy_on_battery = report(&window(40, |s| {
            s.cpu = 60.0;
            s.cpu_speed = Some(48.0);
            s.on_battery = true;
        }));
        let f = busy_on_battery
            .findings
            .iter()
            .find(|f| f.rule == Rule::CpuSlowed)
            .unwrap();
        assert!(f.title.contains("48% of its normal speed to save battery"));
        let plugged = report(&window(40, |s| {
            s.cpu = 60.0;
            s.cpu_speed = Some(55.0);
        }));
        let f = plugged
            .findings
            .iter()
            .find(|f| f.rule == Rule::CpuSlowed)
            .unwrap();
        assert!(f.detail.contains("cannot read the temperature"));
        // A slow clock while idle is normal power saving, not a finding.
        let idle = report(&window(40, |s| s.cpu_speed = Some(30.0)));
        assert!(!rules(&idle).contains(&Rule::CpuSlowed));
        // No counter: nothing claimed.
        let none = report(&window(40, |s| {
            s.cpu = 90.0;
            s.cpu_speed = None;
        }));
        assert!(!rules(&none).contains(&Rule::CpuSlowed));
    }

    #[test]
    fn windows_update_and_defender_are_named_and_not_blamed_as_apps() {
        let r = report(&window(310, |s| {
            s.apps
                .push(app("app:tiworker.exe", "tiworker.exe", 22.0, GB));
            s.apps.push(app("app:msmpeng.exe", "msmpeng.exe", 12.0, GB));
        }));
        let titles: Vec<&str> = r.findings.iter().map(|f| f.title.as_str()).collect();
        assert!(
            titles
                .iter()
                .any(|t| t.starts_with("Windows Update is installing updates (22% CPU)")),
            "{titles:?}"
        );
        assert!(
            titles
                .iter()
                .any(|t| t.starts_with("Microsoft Defender is scanning files (12% CPU)")),
            "{titles:?}"
        );
        assert!(!rules(&r).contains(&Rule::AppCpu));
        let svchost = WindowsTask::of("svchost.exe", "Service Host: Windows Update");
        assert_eq!(svchost, Some(WindowsTask::Update));
        assert_eq!(
            WindowsTask::of("svchost.exe", "Service Host: DNS Client"),
            None
        );
    }

    #[test]
    fn a_busy_gpu_and_a_fresh_start() {
        let r = report(&window(70, |s| {
            s.gpu = 97.0;
            s.uptime = MINUTE;
            let mut g = app("app:game", "game.exe", 5.0, GB);
            g.gpu = 95.0;
            s.apps.push(g);
        }));
        let got = rules(&r);
        assert!(got.contains(&Rule::GpuBusy));
        assert!(got.contains(&Rule::JustStarted));
        assert_eq!(
            r.findings
                .iter()
                .find(|f| f.rule == Rule::GpuBusy)
                .unwrap()
                .apps[0]
                .title,
            "game"
        );
    }

    #[test]
    fn one_cause_is_one_finding() {
        // One runaway app: the CPU is busy because of it, for 5 minutes too.
        let r = report(&window(310, |s| {
            s.cpu = 99.0;
            s.apps.push(app("app:runaway", "runaway.exe", 90.0, GB));
        }));
        assert_eq!(rules(&r), vec![Rule::CpuBusy]);
        // Memory and the commit limit: one card.
        let r = report(&window(10, |s| {
            s.memory_used = 15 * GB;
            s.commit_used = 19 * GB;
            let mut b = app("app:chrome.exe", "chrome.exe", 1.0, 3 * GB);
            b.processes = 40;
            s.apps.push(b);
        }));
        assert_eq!(rules(&r), vec![Rule::MemoryFull, Rule::Browser]);
        assert!(
            r.findings[0]
                .detail
                .starts_with("Windows is close to its memory limit")
        );
        assert_eq!(r.findings[1].severity, Severity::Info);
    }

    #[test]
    fn energy_saver_while_plugged_in_and_an_unknown_power_source() {
        let saver = report(&window(40, |s| {
            s.cpu = 60.0;
            s.cpu_speed = Some(50.0);
            s.battery_saver = true;
        }));
        let f = saver
            .findings
            .iter()
            .find(|f| f.rule == Rule::CpuSlowed)
            .unwrap();
        assert!(
            f.title.starts_with("Energy saver is slowing the CPU"),
            "{}",
            f.title
        );
        assert!(!f.detail.contains("charger"));
        let unknown = report(&window(40, |s| {
            s.cpu = 60.0;
            s.cpu_speed = Some(50.0);
            s.power_known = false;
        }));
        let f = unknown
            .findings
            .iter()
            .find(|f| f.rule == Rule::CpuSlowed)
            .unwrap();
        assert!(f.detail.starts_with("Windows may be saving power"));
        assert!(
            unknown
                .checks
                .iter()
                .any(|c| c.value.contains("power source unknown"))
        );
    }

    #[test]
    fn findings_are_sorted_most_serious_first() {
        let r = report(&window(60, |s| {
            s.cpu = 99.0;
            s.uptime = MINUTE;
        }));
        assert_eq!(r.findings.first().unwrap().severity, Severity::Problem);
        assert_eq!(r.findings.last().unwrap().severity, Severity::Info);
    }

    #[test]
    fn words() {
        assert_eq!(size(3 * GB + GB / 10), "3.1 GB");
        assert_eq!(size(640 * 1_048_576), "640 MB");
        assert_eq!(uptime_words(45 * MINUTE), "45 minutes");
        assert_eq!(uptime_words(MINUTE), "1 minute");
        assert_eq!(uptime_words(80 * MINUTE), "1 hour 20 minutes");
        assert_eq!(uptime_words(120 * MINUTE), "2 hours");
        assert_eq!(uptime_words(3 * 1440 * MINUTE), "3 days");
    }
}
