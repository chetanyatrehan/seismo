//! What the Startup page shows, worked out from the starts of Windows and the startup
//! entries: the figures, the timeline bars and the table rows. Pure functions, tested
//! without the UI.

use std::collections::HashMap;

use seismo_core::boot::{Boot, BootKind, Millis, usual};
use seismo_core::startup::Entry;

/// Delayed starts are this many seconds after sign-in.
pub const DELAY_SECONDS: u32 = 60;
/// How many earlier starts the "usual" time is the median of.
const USUAL_OF: usize = 10;
/// How many startup apps get their own bar on the timeline; the rest are summed up.
const APP_BARS: usize = 9;

/// "4.1 s", "28 s", "1 min 12 s".
pub fn seconds(ms: Millis) -> String {
    let ms = ms.max(0);
    if ms < 9_950 {
        return format!("{:.1} s", ms as f64 / 1000.0);
    }
    // Whole seconds from here, rounded first so 119.6 s is "2 min 0 s", not "1 min 60 s".
    let s = (ms + 500) / 1000;
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min {} s", s / 60, s % 60)
    }
}

/// "+2.1 s" or "−1.0 s" (a real minus sign).
pub fn difference(ms: Millis) -> String {
    let sign = if ms >= 0 { "+" } else { "\u{2212}" };
    format!("{sign}{}", seconds(ms.abs()))
}

/// Everything the user waits through: power on to the sign-in screen, and sign-in to the
/// last startup app. The time at the sign-in screen is not counted.
pub fn total(b: &Boot) -> Option<Millis> {
    Some(b.boot_ms()? + b.after_sign_in_ms()?)
}

/// One of the four figures above the timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    pub label: &'static str,
    pub value: String,
    pub detail: String,
    /// Shown in red: slower than usual.
    pub warn: bool,
}

pub fn figures(boots: &[Boot], i: usize) -> Vec<Figure> {
    let Some(b) = boots.get(i) else {
        return Vec::new();
    };
    let or_dash = |v: Option<Millis>| v.map_or_else(|| "not recorded".to_string(), seconds);
    let slowest = b.apps.iter().max_by_key(|a| a.ms());
    let usual_total = usual(boots, i, USUAL_OF, total);
    let (compare, warn) = match (total(b), usual_total) {
        (Some(t), Some(u)) => (difference(t - u), t - u > 3_000),
        _ => ("–".to_string(), false),
    };
    vec![
        Figure {
            label: "BOOT",
            value: or_dash(b.boot_ms()),
            detail: match b.firmware_ms {
                Some(f) => format!("to sign-in screen · firmware {}", seconds(f as Millis)),
                None => "Windows start to sign-in screen".to_string(),
            },
            warn: false,
        },
        Figure {
            label: "SIGN-IN TO DESKTOP",
            value: or_dash(b.sign_in_ms()),
            detail: match b.waited_ms() {
                Some(w) => format!("after {} at the sign-in screen", seconds(w)),
                None => "to the taskbar".to_string(),
            },
            warn: false,
        },
        Figure {
            label: "STARTUP APPS",
            value: or_dash(b.apps_ms()),
            detail: match slowest {
                Some(a) => format!(
                    "{} apps · slowest {} {}",
                    b.apps.len(),
                    short(&a.name),
                    seconds(a.ms())
                ),
                None => "no startup apps recorded".to_string(),
            },
            warn: false,
        },
        Figure {
            label: "COMPARED WITH USUAL",
            value: compare,
            detail: match usual_total {
                Some(u) => format!(
                    "{} in all · usually {}",
                    total(b).map_or("–".to_string(), seconds),
                    seconds(u)
                ),
                None => format!("too few earlier {}", kind_plural(b.kind)),
            },
            warn,
        },
    ]
}

/// An exe name without `.exe`.
fn short(name: &str) -> &str {
    name.strip_suffix(".exe")
        .or_else(|| name.strip_suffix(".EXE"))
        .unwrap_or(name)
}

fn kind_plural(k: BootKind) -> &'static str {
    match k {
        BootKind::Cold => "cold boots",
        BootKind::FastStartup => "Fast Startup boots",
        BootKind::Hibernate => "resumes",
        BootKind::Unknown => "starts",
    }
}

/// A bar on the start-up timeline, with x from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    pub value: String,
    pub x0: f32,
    pub x1: f32,
    /// 0 firmware, 1 Windows, 2 sign-in, 3 a startup app.
    pub kind: i32,
}

/// The timeline: one row per phase and per startup app. Time runs from power-on to the
/// last startup app, without the time at the sign-in screen (shown by `gap_at`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub bars: Vec<Bar>,
    /// Seconds marks along the bottom: x and label.
    pub marks: Vec<(f32, String)>,
    /// Where the time at the sign-in screen was taken out, 0 to 1, if it was.
    pub gap_at: Option<f32>,
    pub gap_label: String,
}

pub fn timeline(b: &Boot) -> Timeline {
    let firmware = b.firmware_ms.map_or(0, |f| f as Millis);
    let origin = b.start - firmware;
    let waited = b.waited_ms().unwrap_or(0).max(0);
    // Time on the axis: before sign-in as is; after it, without the wait.
    let axis = |t: Millis| -> Millis {
        match b.signed_in {
            Some(s) if t >= s => t - origin - waited,
            _ => t - origin,
        }
    };
    let Some(end) = b.ready().or(b.sign_in_ready).map(axis) else {
        return Timeline::default();
    };
    let span = end.max(1) as f32;
    let x = |ms: Millis| (ms as f32 / span).clamp(0.0, 1.0);
    let mut bars = Vec::new();
    if firmware > 0 {
        bars.push(Bar {
            label: "Firmware".into(),
            value: seconds(firmware),
            x0: 0.0,
            x1: x(firmware),
            kind: 0,
        });
    }
    if let Some(ready) = b.sign_in_ready {
        bars.push(Bar {
            label: "Windows".into(),
            value: seconds(ready - b.start),
            x0: x(firmware),
            x1: x(axis(ready)),
            kind: 1,
        });
    }
    if let (Some(signed), Some(taskbar)) = (b.signed_in, b.taskbar_ready) {
        bars.push(Bar {
            label: "Sign-in".into(),
            value: seconds(taskbar - signed),
            x0: x(axis(signed)),
            x1: x(axis(taskbar)),
            kind: 2,
        });
    }
    let mut apps: Vec<_> = b.apps.iter().collect();
    apps.sort_by_key(|a| a.started);
    // The longest get their own bar, in the order Windows started them; the rest share one.
    let mut by_length: Vec<_> = apps.clone();
    by_length.sort_by_key(|a| std::cmp::Reverse(a.ms()));
    let shown: Vec<_> = by_length.iter().take(APP_BARS).map(|a| a.started).collect();
    let mut others = (0, Millis::MAX, Millis::MIN, 0usize);
    for a in apps {
        if shown.contains(&a.started) {
            bars.push(Bar {
                label: short(&a.name).to_string(),
                value: seconds(a.ms()),
                x0: x(axis(a.started)),
                x1: x(axis(a.finished)),
                kind: 3,
            });
        } else {
            others = (
                others.0 + a.ms(),
                others.1.min(a.started),
                others.2.max(a.finished),
                others.3 + 1,
            );
        }
    }
    if others.3 > 0 {
        bars.push(Bar {
            label: format!("{} more apps", others.3),
            value: seconds(others.0),
            x0: x(axis(others.1)),
            x1: x(axis(others.2)),
            kind: 3,
        });
    }
    let step = [1_000, 2_000, 5_000, 10_000, 20_000, 30_000, 60_000]
        .into_iter()
        .find(|s| end / s <= 10)
        .unwrap_or(120_000);
    let marks = (0..=end / step)
        .map(|k| (x(k * step), format!("{} s", k * step / 1000)))
        .collect();
    let (gap_at, gap_label) = match b.signed_in {
        Some(s) if waited > 0 => (
            Some(x(axis(s))),
            format!("{} at the sign-in screen, not counted", seconds(waited)),
        ),
        _ => (None, String::new()),
    };
    Timeline {
        bars,
        marks,
        gap_at,
        gap_label,
    }
}

/// The status of an entry, with Seismo's delay tasks taken into account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    On,
    Off,
    /// Off, and started by Seismo's task this many seconds after sign-in.
    Delayed(u32),
    /// Seismo's task starts it later, but the entry was turned on again too: it would start
    /// twice.
    Twice(u32),
}

impl Status {
    pub fn label(self) -> String {
        match self {
            Status::On => "On".into(),
            Status::Off => "Off".into(),
            Status::Delayed(s) => format!("Delayed {s} s"),
            Status::Twice(_) => "On and delayed: starts twice".into(),
        }
    }
}

/// A command line made comparable: lower case, no quotes, single spaces.
fn normalise(command: &str) -> String {
    command
        .to_lowercase()
        .replace('"', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// How long Windows took to start an entry at a start. Windows logs the end of each command
/// line (from the exe name on), so it is matched against the end of the entry's command:
/// `Update.exe --processStart Chat app.exe` tells Chat app from Team chat, which both start
/// through an `Update.exe`. Only Run keys and Startup folders are started this way; tasks
/// and Store apps get no time.
fn launch_ms(e: &Entry, boot: &Boot) -> Option<Millis> {
    use seismo_core::startup::Source;
    if matches!(e.source, Source::Task | Source::StoreApp) {
        return None;
    }
    let command = normalise(&e.command);
    let exe = e
        .exe
        .as_deref()
        .and_then(|p| p.rsplit(['\\', '/']).next())
        .map(str::to_lowercase);
    boot.apps
        .iter()
        .find(|a| {
            let logged = normalise(&a.command);
            if logged.contains(' ') {
                // With arguments: the entry's command must end with exactly this.
                ends_with_path(&command, &logged)
            } else {
                // The exe alone: the entry must run that exe with no arguments, or be a
                // shortcut to it.
                ends_with_path(&command, &logged) || exe.as_deref() == Some(logged.as_str())
            }
        })
        .map(seismo_core::boot::AppLaunch::ms)
}

/// Whether `command` ends with `tail`, starting at a whole file name: `onedrive.exe`
/// matches `c:\x\onedrive.exe` but `drive.exe` does not.
fn ends_with_path(command: &str, tail: &str) -> bool {
    if !command.ends_with(tail) {
        return false;
    }
    let before = command[..command.len() - tail.len()].chars().next_back();
    matches!(before, None | Some('\\' | '/' | ' '))
}

/// One row of the entries table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryRow {
    pub id: String,
    pub name: String,
    pub source: String,
    /// How long Windows took to start it at the shown start, if it ran.
    pub last_ms: Option<Millis>,
    pub status: Status,
    pub exe: Option<String>,
    /// What the buttons offer: turning it on or off, and delaying or undoing a delay.
    pub can_switch: bool,
    pub can_delay: bool,
}

/// The table rows: what is on (or delayed) first, slowest at the last start first; then
/// what is off, by name.
pub fn rows(
    entries: &[Entry],
    delays: &HashMap<String, u32>,
    boot: Option<&Boot>,
) -> Vec<EntryRow> {
    let launch = |e: &Entry| launch_ms(e, boot?);
    let mut out: Vec<EntryRow> = entries
        .iter()
        .map(|e| {
            let status = match (delays.get(&e.id), e.enabled) {
                (Some(&s), true) => Status::Twice(s),
                (Some(&s), false) => Status::Delayed(s),
                (None, true) => Status::On,
                (None, false) => Status::Off,
            };
            EntryRow {
                id: e.id.clone(),
                name: e.name.clone(),
                source: e.source.label().to_string(),
                last_ms: launch(e),
                status,
                exe: e.exe.clone(),
                can_switch: e.switchable,
                can_delay: e.source.can_delay() && e.switchable,
            }
        })
        .collect();
    // Delay tasks whose entry is gone (the app was uninstalled): offer to remove them.
    for (id, &s) in delays {
        if !entries.iter().any(|e| &e.id == id) {
            out.push(EntryRow {
                id: id.clone(),
                name: id
                    .split_once(':')
                    .map_or(id.as_str(), |(_, n)| n)
                    .to_string(),
                source: "Seismo delay task · entry gone".into(),
                last_ms: None,
                status: Status::Delayed(s),
                exe: None,
                can_switch: false,
                can_delay: true,
            });
        }
    }
    let starts = |r: &EntryRow| !matches!(r.status, Status::Off);
    out.sort_by(|a, b| {
        starts(b)
            .cmp(&starts(a))
            .then(b.last_ms.unwrap_or(-1).cmp(&a.last_ms.unwrap_or(-1)))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_core::boot::AppLaunch;
    use seismo_core::startup::Source;

    fn boot() -> Boot {
        let s = 1_000_000;
        Boot {
            start: s,
            kind: BootKind::Cold,
            firmware_ms: Some(4_000),
            sign_in_ready: Some(s + 24_000),
            signed_in: Some(s + 31_000),
            taskbar_ready: Some(s + 35_000),
            apps: vec![
                AppLaunch {
                    name: "OneDrive.exe".into(),
                    command: "OneDrive.exe\" /background".into(),
                    started: s + 50_000,
                    finished: s + 52_600,
                },
                AppLaunch {
                    name: "tray_helper.exe".into(),
                    command: "tray_helper.exe".into(),
                    started: s + 52_600,
                    finished: s + 71_200,
                },
            ],
        }
    }

    #[test]
    fn words_for_times() {
        assert_eq!(seconds(4_072), "4.1 s");
        assert_eq!(seconds(28_200), "28 s");
        assert_eq!(seconds(72_000), "1 min 12 s");
        assert_eq!(seconds(119_600), "2 min 0 s");
        assert_eq!(seconds(9_960), "10 s");
        assert_eq!(difference(2_100), "+2.1 s");
        assert_eq!(difference(-1_000), "\u{2212}1.0 s");
    }

    #[test]
    fn launch_times_match_the_whole_command() {
        let s = 0;
        let launch = |command: &str, ms: Millis| AppLaunch {
            name: seismo_core::boot::exe_name(command),
            command: command.into(),
            started: s,
            finished: s + ms,
        };
        let b = Boot {
            apps: vec![
                launch("Update.exe\" --processStart \"Chat app.exe\"", 3_000),
                launch("Update.exe\" --processStart \"teamchat.exe\"", 5_000),
                launch("OneDrive.exe\" /background", 2_600),
                launch("drive.exe", 9_000),
            ],
            ..boot()
        };
        let run = |name: &str, command: &str| Entry {
            id: format!("run-user:{name}"),
            source: Source::RunUser,
            name: name.into(),
            command: command.into(),
            exe: Some(seismo_core::startup::split_command(command).0),
            enabled: true,
            switchable: true,
        };
        let chatapp = run(
            "Chat app",
            r#""C:\U\Chat app\Update.exe" --processStart "Chat app.exe""#,
        );
        let teamchat = run(
            "Team chat",
            r#""C:\U\teamchat\Update.exe" --processStart "teamchat.exe""#,
        );
        let onedrive = run("OneDrive", r#""C:\U\OneDrive\OneDrive.exe" /background"#);
        assert_eq!(launch_ms(&chatapp, &b), Some(3_000));
        assert_eq!(launch_ms(&teamchat, &b), Some(5_000));
        // "drive.exe" must not match "OneDrive.exe".
        assert_eq!(launch_ms(&onedrive, &b), Some(2_600));
        // A sign-in task with the same exe was not started by the shell: no time.
        let task = Entry {
            source: Source::Task,
            id: "task:\\OneDrive".into(),
            ..onedrive.clone()
        };
        assert_eq!(launch_ms(&task, &b), None);
    }

    #[test]
    fn totals_leave_out_the_wait_at_the_sign_in_screen() {
        // Boot 28 s (4 + 24), then 40.2 s from sign-in to the last app.
        assert_eq!(total(&boot()), Some(28_000 + 40_200));
    }

    #[test]
    fn figures_compare_with_earlier_starts_of_the_same_kind() {
        let mut boots = vec![boot(), boot(), boot()];
        boots[2].apps[1].finished += 5_000;
        let f = figures(&boots, 2);
        assert_eq!(f.len(), 4);
        assert_eq!(f[0].value, "28 s");
        assert_eq!(f[1].value, "4.0 s");
        assert_eq!(f[1].detail, "after 7.0 s at the sign-in screen");
        assert_eq!(f[2].detail, "2 apps · slowest tray_helper 24 s");
        assert_eq!(f[3].value, "+5.0 s");
        assert!(f[3].warn);
        assert_eq!(figures(&boots, 0)[3].value, "–");
        assert!(figures(&[], 0).is_empty());
    }

    #[test]
    fn the_timeline_takes_out_the_wait_and_keeps_order() {
        let t = timeline(&boot());
        let labels: Vec<&str> = t.bars.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Firmware",
                "Windows",
                "Sign-in",
                "OneDrive",
                "tray_helper"
            ]
        );
        // The axis is 28 s + 40.2 s long; the last app ends at the right edge.
        assert!((t.bars[4].x1 - 1.0).abs() < 1e-6);
        // Sign-in starts right where Windows ended: the wait is taken out.
        assert!((t.bars[2].x0 - t.bars[1].x1).abs() < 1e-6);
        assert!(t.gap_at.is_some());
        assert!(t.gap_label.starts_with("7.0 s"));
        assert!(
            t.bars
                .iter()
                .all(|b| b.x0 <= b.x1 && b.x0 >= 0.0 && b.x1 <= 1.0)
        );
        assert!(!t.marks.is_empty());
        assert_eq!(timeline(&Boot::default()), Timeline::default());
    }

    #[test]
    fn many_apps_share_one_bar_beyond_the_first_nine() {
        let mut b = boot();
        b.apps = (0..15)
            .map(|i| AppLaunch {
                name: format!("app{i}.exe"),
                command: format!("app{i}.exe"),
                started: b.start + 50_000 + i * 1000,
                finished: b.start + 50_000 + i * 1000 + 500 + i * 10,
            })
            .collect();
        let t = timeline(&b);
        assert_eq!(t.bars.iter().filter(|b| b.kind == 3).count(), 10);
        assert!(t.bars.last().unwrap().label.starts_with("6 more apps"));
    }

    fn entry(id: &str, name: &str, enabled: bool, exe: &str, source: Source) -> Entry {
        Entry {
            id: id.into(),
            source,
            name: name.into(),
            command: exe.into(),
            exe: Some(exe.into()),
            enabled,
            switchable: source.user_can_switch(),
        }
    }

    #[test]
    fn rows_put_the_slowest_first_and_show_delays() {
        let entries = vec![
            entry(
                "run-user:OneDrive",
                "OneDrive",
                true,
                r"C:\x\OneDrive.exe",
                Source::RunUser,
            ),
            entry(
                "run-user:TrayHelper",
                "TrayHelper",
                false,
                r"C:\x\tray_helper.exe",
                Source::RunUser,
            ),
            entry(
                "run-user:Game launcher",
                "Game launcher",
                false,
                r"C:\x\gamelauncher.exe",
                Source::RunUser,
            ),
            entry(
                "run-machine:Sec",
                "SecurityHealth",
                true,
                r"C:\x\SecurityHealthSystray.exe",
                Source::RunMachine,
            ),
        ];
        let mut entries = entries;
        // Windows logged OneDrive with its argument; the entry has it too.
        entries[0].command = r#""C:\x\OneDrive.exe" /background"#.into();
        let mut delays = HashMap::new();
        delays.insert("run-user:TrayHelper".to_string(), 60);
        delays.insert("run-user:Gone".to_string(), 60);
        let b = boot();
        let r = rows(&entries, &delays, Some(&b));
        let names: Vec<&str> = r.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["TrayHelper", "OneDrive", "Gone", "SecurityHealth", "Game launcher"]
        );
        assert_eq!(r[0].status, Status::Delayed(60));
        assert_eq!(r[0].last_ms, Some(18_600));
        assert_eq!(r[1].last_ms, Some(2_600));
        let gone = r.iter().find(|r| r.name == "Gone").unwrap();
        assert!(gone.source.contains("entry gone") && gone.can_delay && !gone.can_switch);
        let sec = r.iter().find(|r| r.name == "SecurityHealth").unwrap();
        assert!(!sec.can_switch && !sec.can_delay);
        // Turned back on elsewhere while delayed: it would start twice.
        let mut on_again = entries.clone();
        on_again[1].enabled = true;
        let r = rows(&on_again, &delays, Some(&b));
        assert_eq!(
            r.iter().find(|r| r.name == "TrayHelper").unwrap().status,
            Status::Twice(60)
        );
    }
}
