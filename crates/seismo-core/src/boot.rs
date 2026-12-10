//! How long each start of the PC took, built from Windows event log records.
//!
//! The collector reads the records; this module turns each into a [`BootEvent`] and groups
//! them into [`Boot`]s, one per start of Windows. Which events are used, and why, is in
//! `docs/decisions/0003-startup.md`.

use crate::xml;

/// Milliseconds since 1970-01-01 UTC.
pub type Millis = i64;

const SECOND: Millis = 1_000;
const MINUTE: Millis = 60 * SECOND;

/// How Windows started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BootKind {
    /// A full start from power off.
    Cold,
    /// "Fast Startup": Windows restored its kernel from disk instead of starting it fresh.
    FastStartup,
    /// Resumed from hibernation.
    Hibernate,
    #[default]
    Unknown,
}

impl BootKind {
    pub fn from_code(code: u32) -> Self {
        match code {
            0 => BootKind::Cold,
            1 => BootKind::FastStartup,
            2 => BootKind::Hibernate,
            _ => BootKind::Unknown,
        }
    }

    pub fn code(self) -> u32 {
        match self {
            BootKind::Cold => 0,
            BootKind::FastStartup => 1,
            BootKind::Hibernate => 2,
            BootKind::Unknown => 9,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BootKind::Cold => "cold boot",
            BootKind::FastStartup => "Fast Startup",
            BootKind::Hibernate => "resume from hibernation",
            BootKind::Unknown => "start",
        }
    }
}

/// One event log record that matters for start-up times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BootEvent {
    /// `Kernel-General` 12: Windows started.
    KernelStart { time: Millis },
    /// `Kernel-Boot` 27: the boot type.
    Kind { time: Millis, kind: BootKind },
    /// `Kernel-Boot` 30: how long the firmware and the boot manager took, in ms.
    Firmware { time: Millis, ms: u64 },
    /// `Winlogon` 811: Winlogon handles a notification; the first one after a start means
    /// Windows is ready for sign-in.
    SignInReady { time: Millis },
    /// `Winlogon` 1: the user signed in ("Authentication started").
    SignedIn { time: Millis },
    /// `Shell-Core` 9649 for `ImmersiveShellAndTaskbar`: the taskbar is ready.
    TaskbarReady { time: Millis },
    /// `Shell-Core` 9707 or 62408: Windows began starting a startup app.
    AppStarted { time: Millis, command: String },
    /// `Shell-Core` 9708 or 62409: Windows finished starting it.
    AppFinished { time: Millis, command: String },
}

impl BootEvent {
    /// The order of events that share a timestamp.
    fn rank(&self) -> u8 {
        match self {
            BootEvent::KernelStart { .. } => 0,
            BootEvent::Kind { .. } => 1,
            BootEvent::Firmware { .. } => 2,
            BootEvent::SignInReady { .. } => 3,
            BootEvent::SignedIn { .. } => 4,
            BootEvent::TaskbarReady { .. } => 5,
            BootEvent::AppStarted { .. } => 6,
            BootEvent::AppFinished { .. } => 7,
        }
    }

    pub fn time(&self) -> Millis {
        match self {
            BootEvent::KernelStart { time }
            | BootEvent::Kind { time, .. }
            | BootEvent::Firmware { time, .. }
            | BootEvent::SignInReady { time }
            | BootEvent::SignedIn { time }
            | BootEvent::TaskbarReady { time }
            | BootEvent::AppStarted { time, .. }
            | BootEvent::AppFinished { time, .. } => *time,
        }
    }
}

/// Reads one event log record (as Windows renders it to XML) into a [`BootEvent`], if it
/// is one Seismo uses.
pub fn event_from_xml(record: &str) -> Option<BootEvent> {
    let e = xml::parse(record)?;
    let system = e.child("System")?;
    let provider = system.child("Provider")?.attr("Name")?;
    let id: u32 = system.child("EventID")?.text().parse().ok()?;
    let time = parse_system_time(system.child("TimeCreated")?.attr("SystemTime")?)?;
    let data = |name: &str| -> Option<String> {
        e.child("EventData")?
            .children_named("Data")
            .find(|d| d.attr("Name") == Some(name))
            .map(xml::Element::text)
    };
    // Shell-Core records keep their values in UserData or EventData without names: take
    // every value in order.
    let values = || -> Vec<String> {
        let mut out = Vec::new();
        for section in ["EventData", "UserData"] {
            if let Some(s) = e.child(section) {
                for d in s.descendants("Data") {
                    out.push(d.text());
                }
                if out.is_empty() {
                    for c in s.children.iter() {
                        if let xml::Node::Element(inner) = c {
                            for v in inner.children.iter() {
                                if let xml::Node::Element(v) = v {
                                    out.push(v.text());
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    };
    Some(match (provider, id) {
        ("Microsoft-Windows-Kernel-General", 12) => BootEvent::KernelStart { time },
        ("Microsoft-Windows-Kernel-Boot", 27) => BootEvent::Kind {
            time,
            kind: BootKind::from_code(data("BootType")?.parse().ok()?),
        },
        ("Microsoft-Windows-Kernel-Boot", 30) => BootEvent::Firmware {
            time,
            ms: data("ExitBootServicesExit")?.parse().ok()?,
        },
        ("Microsoft-Windows-Winlogon", 811) => BootEvent::SignInReady { time },
        ("Microsoft-Windows-Winlogon", 1) => BootEvent::SignedIn { time },
        ("Microsoft-Windows-Shell-Core", 9649) => {
            if !values().iter().any(|v| v == "ImmersiveShellAndTaskbar") {
                return None;
            }
            BootEvent::TaskbarReady { time }
        }
        ("Microsoft-Windows-Shell-Core", 9707 | 62408) => BootEvent::AppStarted {
            time,
            command: values().into_iter().find(|v| !v.is_empty())?,
        },
        ("Microsoft-Windows-Shell-Core", 9708 | 62409) => BootEvent::AppFinished {
            time,
            // The first value is the process ID; the command follows.
            command: values()
                .into_iter()
                .filter(|v| !v.is_empty())
                .find(|v| v.parse::<u64>().is_err())?,
        },
        _ => return None,
    })
}

/// `2026-12-09T05:08:41.7241234Z` as milliseconds since 1970 UTC.
pub fn parse_system_time(s: &str) -> Option<Millis> {
    let s = s.strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: u32 = d.next()?.parse().ok()?;
    let day: u32 = d.next()?.parse().ok()?;
    let (hms, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut t = hms.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let m: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || h > 23 || m > 59 || sec > 60 {
        return None;
    }
    let ms: i64 = format!("{:0<3}", &fraction[..fraction.len().min(3)])
        .parse()
        .ok()?;
    Some(days_from_civil(year, month, day) * 86_400_000 + ((h * 60 + m) * 60 + sec) * 1000 + ms)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// One startup app, as Windows started it after sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppLaunch {
    /// The exe file name, for example `OneDrive.exe`.
    pub name: String,
    /// The command as Shell-Core logs it: the end of the command line, from the exe name
    /// on, for example `OneDrive.exe" /background`. Matched against startup entries.
    pub command: String,
    pub started: Millis,
    pub finished: Millis,
}

impl AppLaunch {
    pub fn ms(&self) -> Millis {
        self.finished - self.started
    }
}

/// One start of Windows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Boot {
    /// When Windows started (the kernel).
    pub start: Millis,
    pub kind: BootKind,
    /// Firmware and boot manager, before Windows.
    pub firmware_ms: Option<u64>,
    pub sign_in_ready: Option<Millis>,
    pub signed_in: Option<Millis>,
    pub taskbar_ready: Option<Millis>,
    pub apps: Vec<AppLaunch>,
}

impl Boot {
    /// Power on to the sign-in screen: firmware plus Windows.
    pub fn boot_ms(&self) -> Option<Millis> {
        let windows = self.sign_in_ready? - self.start;
        Some(windows + self.firmware_ms.map_or(0, |f| f as Millis))
    }

    /// Time at the sign-in screen before signing in. Not the PC's doing.
    pub fn waited_ms(&self) -> Option<Millis> {
        Some(self.signed_in? - self.sign_in_ready?)
    }

    /// Signing in to the taskbar.
    pub fn sign_in_ms(&self) -> Option<Millis> {
        Some(self.taskbar_ready? - self.signed_in?)
    }

    /// From the first startup app to the last one Windows finished starting.
    pub fn apps_ms(&self) -> Option<Millis> {
        let first = self.apps.iter().map(|a| a.started).min()?;
        let last = self.apps.iter().map(|a| a.finished).max()?;
        Some(last - first)
    }

    /// When the desktop was ready: the taskbar and every startup app.
    pub fn ready(&self) -> Option<Millis> {
        let apps = self.apps.iter().map(|a| a.finished).max();
        match (self.taskbar_ready, apps) {
            (Some(t), Some(a)) => Some(t.max(a)),
            (t, a) => t.or(a),
        }
    }

    /// Signing in to ready, the part the user waits through after typing a PIN.
    pub fn after_sign_in_ms(&self) -> Option<Millis> {
        Some(self.ready()? - self.signed_in?)
    }
}

/// How far from its start an event may be to still belong to it.
const NEAR_START: Millis = 10 * SECOND;
/// Windows starts the startup apps within minutes of sign-in.
const APPS_WITHIN: Millis = 10 * MINUTE;
/// The taskbar appears within minutes of sign-in.
const TASKBAR_WITHIN: Millis = 5 * MINUTE;

/// Groups events into starts of Windows, oldest first. Each start takes only the first
/// sign-in after it: signing in again later (after signing out, or unlocking) is not part
/// of the start.
pub fn assemble(events: &[BootEvent]) -> Vec<Boot> {
    let mut sorted: Vec<&BootEvent> = events.iter().collect();
    // Records in the same millisecond keep the order in which Windows writes them.
    sorted.sort_by_key(|e| (e.time(), e.rank()));
    let starts: Vec<Millis> = sorted
        .iter()
        .filter_map(|e| match e {
            BootEvent::KernelStart { time } => Some(*time),
            _ => None,
        })
        .collect();
    let mut boots = Vec::with_capacity(starts.len());
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(Millis::MAX);
        let mine: Vec<&BootEvent> = sorted
            .iter()
            .copied()
            .filter(|e| e.time() >= start - NEAR_START && e.time() < end)
            .collect();
        let mut boot = Boot {
            start,
            ..Default::default()
        };
        for e in &mine {
            match e {
                BootEvent::Kind { time, kind } if (time - start).abs() <= NEAR_START => {
                    boot.kind = *kind;
                }
                BootEvent::Firmware { time, ms } if (time - start).abs() <= NEAR_START => {
                    boot.firmware_ms = Some(*ms);
                }
                BootEvent::SignInReady { time }
                    if *time >= start && boot.sign_in_ready.is_none() =>
                {
                    boot.sign_in_ready = Some(*time);
                }
                BootEvent::SignedIn { time }
                    if boot.signed_in.is_none()
                        && boot.sign_in_ready.is_some_and(|r| *time >= r) =>
                {
                    boot.signed_in = Some(*time);
                }
                _ => {}
            }
        }
        if let Some(signed_in) = boot.signed_in {
            boot.taskbar_ready = mine.iter().find_map(|e| match e {
                BootEvent::TaskbarReady { time }
                    if *time >= signed_in && *time - signed_in <= TASKBAR_WITHIN =>
                {
                    Some(*time)
                }
                _ => None,
            });
            boot.apps = launches(&mine, signed_in, signed_in + APPS_WITHIN);
        }
        boots.push(boot);
    }
    boots
}

/// Pairs "started" and "finished" records of startup apps between `from` and `to`.
fn launches(events: &[&BootEvent], from: Millis, to: Millis) -> Vec<AppLaunch> {
    let mut open: Vec<(String, Millis)> = Vec::new();
    let mut out = Vec::new();
    for e in events {
        match e {
            BootEvent::AppStarted { time, command } if *time >= from && *time <= to => {
                open.push((command.clone(), *time));
            }
            BootEvent::AppFinished { time, command } if *time >= from && *time <= to => {
                if let Some(i) = open.iter().position(|(c, _)| c == command) {
                    let (command, started) = open.remove(i);
                    out.push(AppLaunch {
                        name: exe_name(&command),
                        command,
                        started,
                        finished: *time,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// The exe file name in a command as Shell-Core logs it, for example
/// `tray_helper.exe" --minimized` gives `tray_helper.exe`.
pub fn exe_name(command: &str) -> String {
    let lower = command.to_ascii_lowercase();
    let end = lower.find(".exe").map_or(command.len(), |i| i + 4);
    let path = command[..end].trim_matches(|c: char| c == '"' || c.is_whitespace());
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// The median of `values`, or `None` if there are none.
pub fn median(values: &mut [Millis]) -> Option<Millis> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2
    })
}

/// The usual time of a measure over the `n` starts of the same kind before `boots[i]`.
pub fn usual(
    boots: &[Boot],
    i: usize,
    n: usize,
    measure: impl Fn(&Boot) -> Option<Millis>,
) -> Option<Millis> {
    let kind = boots.get(i)?.kind;
    let mut values: Vec<Millis> = boots[..i]
        .iter()
        .rev()
        .filter(|b| b.kind == kind)
        .filter_map(&measure)
        .take(n)
        .collect();
    median(&mut values)
}

/// Saves starts as text, one line per start and one per app: tab-separated, with `-` for
/// a value that was not recorded.
pub fn to_text(boots: &[Boot]) -> String {
    let opt = |v: Option<Millis>| v.map_or("-".to_string(), |v| v.to_string());
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let mut s = String::from("# Seismo boots 1\n");
    for b in boots {
        s.push_str(&format!(
            "B\t{}\t{}\t{}\t{}\t{}\t{}\n",
            b.start,
            b.kind.code(),
            opt(b.firmware_ms.map(|f| f as Millis)),
            opt(b.sign_in_ready),
            opt(b.signed_in),
            opt(b.taskbar_ready)
        ));
        for a in &b.apps {
            s.push_str(&format!(
                "A\t{}\t{}\t{}\t{}\n",
                a.started,
                a.finished,
                clean(&a.name),
                clean(&a.command)
            ));
        }
    }
    s
}

/// The earliest and latest start Seismo accepts from its file: 2000 to 2100.
const OLDEST_START: Millis = 946_684_800_000;
const NEWEST_START: Millis = 4_102_444_800_000;
/// Every time in a start lies within a day of it.
const START_SPAN: Millis = 86_400_000;
/// At most this many startup apps are kept for one start.
const MAX_APPS: usize = 500;

/// Keeps a saved start only if its times make sense, and drops the times and apps that do
/// not, so a damaged or edited file can never make the Startup page draw a timeline
/// millions of seconds long or stop reading new starts.
fn sane(mut b: Boot) -> Option<Boot> {
    if !(OLDEST_START..=NEWEST_START).contains(&b.start) {
        return None;
    }
    let within = |t: Option<Millis>| t.filter(|t| (b.start..=b.start + START_SPAN).contains(t));
    b.sign_in_ready = within(b.sign_in_ready);
    b.signed_in = within(b.signed_in);
    b.taskbar_ready = within(b.taskbar_ready);
    b.firmware_ms = b.firmware_ms.filter(|f| *f <= 600_000);
    let start = b.start;
    b.apps.retain(|a| {
        a.started >= start && a.started <= a.finished && a.finished <= start + START_SPAN
    });
    b.apps.truncate(MAX_APPS);
    Some(b)
}

/// Reads what [`to_text`] wrote. Lines that cannot be read are skipped, and so are starts
/// whose times make no sense.
pub fn from_text(text: &str) -> Vec<Boot> {
    read_text(text).into_iter().filter_map(sane).collect()
}

fn read_text(text: &str) -> Vec<Boot> {
    let mut boots: Vec<Boot> = Vec::new();
    let opt = |s: &str| -> Option<Millis> { s.parse().ok() };
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["B", start, kind, firmware, ready, signed, taskbar] => {
                let Ok(start) = start.parse() else { continue };
                boots.push(Boot {
                    start,
                    kind: BootKind::from_code(kind.parse().unwrap_or(9)),
                    firmware_ms: firmware.parse().ok(),
                    sign_in_ready: opt(ready),
                    signed_in: opt(signed),
                    taskbar_ready: opt(taskbar),
                    apps: Vec::new(),
                });
            }
            ["A", started, finished, name, rest @ ..] if rest.len() <= 1 => {
                let (Ok(started), Ok(finished)) = (started.parse(), finished.parse()) else {
                    continue;
                };
                if let Some(b) = boots.last_mut() {
                    b.apps.push(AppLaunch {
                        name: (*name).to_string(),
                        // Files from before the command was kept have only the name.
                        command: rest
                            .first()
                            .map_or_else(|| (*name).to_string(), |c| (*c).to_string()),
                        started,
                        finished,
                    });
                }
            }
            _ => {}
        }
    }
    boots
}

/// Joins saved starts with starts just read from the event logs, oldest first, keeping
/// the last `keep`. A start in both keeps the version with more detail, because Windows'
/// logs lose old records.
pub fn merge(saved: Vec<Boot>, fresh: Vec<Boot>, keep: usize) -> Vec<Boot> {
    let detail = |b: &Boot| {
        b.apps.len()
            + usize::from(b.firmware_ms.is_some())
            + usize::from(b.sign_in_ready.is_some())
            + usize::from(b.signed_in.is_some())
            + usize::from(b.taskbar_ready.is_some())
    };
    let mut all: Vec<Boot> = saved;
    for b in fresh {
        // The same start, read twice, can differ by a few milliseconds at most.
        match all.iter_mut().find(|s| (s.start - b.start).abs() < SECOND) {
            Some(s) if detail(&b) >= detail(s) => *s = b,
            Some(_) => {}
            None => all.push(b),
        }
    }
    all.sort_by_key(|b| b.start);
    let extra = all.len().saturating_sub(keep);
    all.drain(..extra);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Millis = 1_796_792_921_716; // 2026-12-09 05:08:41.716 UTC

    fn s(seconds: f64) -> Millis {
        T + (seconds * 1000.0) as Millis
    }

    fn day() -> Vec<BootEvent> {
        vec![
            BootEvent::KernelStart { time: s(0.0) },
            BootEvent::Kind {
                time: s(0.0),
                kind: BootKind::Cold,
            },
            BootEvent::Firmware {
                time: s(0.008),
                ms: 4072,
            },
            BootEvent::SignInReady { time: s(24.159) },
            BootEvent::SignInReady { time: s(24.160) },
            BootEvent::SignedIn { time: s(31.654) },
            BootEvent::TaskbarReady { time: s(35.608) },
            BootEvent::AppStarted {
                time: s(50.351),
                command: "SecurityHealthSystray.exe".into(),
            },
            BootEvent::AppFinished {
                time: s(50.811),
                command: "SecurityHealthSystray.exe".into(),
            },
            BootEvent::AppStarted {
                time: s(55.895),
                command: "tray_helper.exe\" --minimized".into(),
            },
            BootEvent::AppFinished {
                time: s(74.540),
                command: "tray_helper.exe\" --minimized".into(),
            },
            // Unlocking the PC later is another "Authentication started".
            BootEvent::SignedIn { time: s(4000.0) },
        ]
    }

    #[test]
    fn a_start_is_split_into_its_phases() {
        let boots = assemble(&day());
        assert_eq!(boots.len(), 1);
        let b = &boots[0];
        assert_eq!(b.kind, BootKind::Cold);
        assert_eq!(b.boot_ms(), Some(4072 + 24_159));
        assert_eq!(b.waited_ms(), Some(31_654 - 24_159));
        assert_eq!(b.sign_in_ms(), Some(35_608 - 31_654));
        assert_eq!(b.apps.len(), 2);
        assert_eq!(b.apps[1].name, "tray_helper.exe");
        assert_eq!(b.apps[1].ms(), 74_540 - 55_895);
        assert_eq!(b.apps_ms(), Some(74_540 - 50_351));
        assert_eq!(b.ready(), Some(s(74.540)));
        assert_eq!(b.after_sign_in_ms(), Some(74_540 - 31_654));
    }

    #[test]
    fn events_go_to_their_own_start() {
        let mut events = day();
        let next = 3 * 3_600_000;
        events.extend(day().into_iter().map(|e| shift(e, next)));
        let boots = assemble(&events);
        assert_eq!(boots.len(), 2);
        assert_eq!(boots[1].start, T + next);
        assert_eq!(boots[1].apps.len(), 2);
        // The first start's unlock at 4000 s comes after the second start, so it is ignored.
        assert_eq!(boots[0].signed_in, Some(s(31.654)));
    }

    fn shift(e: BootEvent, by: Millis) -> BootEvent {
        match e {
            BootEvent::KernelStart { time } => BootEvent::KernelStart { time: time + by },
            BootEvent::Kind { time, kind } => BootEvent::Kind {
                time: time + by,
                kind,
            },
            BootEvent::Firmware { time, ms } => BootEvent::Firmware {
                time: time + by,
                ms,
            },
            BootEvent::SignInReady { time } => BootEvent::SignInReady { time: time + by },
            BootEvent::SignedIn { time } => BootEvent::SignedIn { time: time + by },
            BootEvent::TaskbarReady { time } => BootEvent::TaskbarReady { time: time + by },
            BootEvent::AppStarted { time, command } => BootEvent::AppStarted {
                time: time + by,
                command,
            },
            BootEvent::AppFinished { time, command } => BootEvent::AppFinished {
                time: time + by,
                command,
            },
        }
    }

    #[test]
    fn missing_events_leave_phases_unknown() {
        let boots = assemble(&[BootEvent::KernelStart { time: T }]);
        let b = &boots[0];
        assert_eq!(b.kind, BootKind::Unknown);
        assert_eq!(b.boot_ms(), None);
        assert_eq!(b.waited_ms(), None);
        assert_eq!(b.apps_ms(), None);
        assert_eq!(b.ready(), None);
        // No sign-in recorded: startup apps cannot be placed, so none are taken.
        let mut events = day();
        events.retain(|e| !matches!(e, BootEvent::SignedIn { .. }));
        assert!(assemble(&events)[0].apps.is_empty());
    }

    #[test]
    fn reads_records_rendered_by_windows() {
        let general = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='Microsoft-Windows-Kernel-General'/><EventID>12</EventID><TimeCreated SystemTime='2026-12-09T05:08:41.7160000Z'/></System><EventData><Data Name='MajorVersion'>10</Data></EventData></Event>";
        assert_eq!(
            event_from_xml(general),
            Some(BootEvent::KernelStart { time: T })
        );
        let kind = "<Event><System><Provider Name='Microsoft-Windows-Kernel-Boot'/><EventID>27</EventID><TimeCreated SystemTime='2026-12-09T05:08:41.716Z'/></System><EventData><Data Name='BootType'>1</Data><Data Name='LoadOptions'> NOVGA</Data></EventData></Event>";
        assert_eq!(
            event_from_xml(kind),
            Some(BootEvent::Kind {
                time: T,
                kind: BootKind::FastStartup
            })
        );
        let taskbar = "<Event><System><Provider Name='Microsoft-Windows-Shell-Core'/><EventID>9649</EventID><TimeCreated SystemTime='2026-12-09T05:09:17.324Z'/></System><EventData><Data Name='Name'>ImmersiveShellAndTaskbar</Data></EventData></Event>";
        assert!(matches!(
            event_from_xml(taskbar),
            Some(BootEvent::TaskbarReady { .. })
        ));
        let other = taskbar.replace("ImmersiveShellAndTaskbar", "PrelaunchAtLogon");
        assert_eq!(event_from_xml(&other), None);
        let finished = "<Event><System><Provider Name='Microsoft-Windows-Shell-Core'/><EventID>9708</EventID><TimeCreated SystemTime='2026-12-09T05:09:32.527Z'/></System><EventData><Data Name='ProcessId'>18136</Data><Data Name='Command'>SecurityHealthSystray.exe</Data></EventData></Event>";
        assert_eq!(
            event_from_xml(finished),
            Some(BootEvent::AppFinished {
                time: parse_system_time("2026-12-09T05:09:32.527Z").unwrap(),
                command: "SecurityHealthSystray.exe".into()
            })
        );
        assert_eq!(event_from_xml("<Event/>"), None);
        assert_eq!(event_from_xml("not xml"), None);
    }

    #[test]
    fn events_in_the_same_millisecond_keep_their_order() {
        let t = T;
        let events = vec![
            BootEvent::AppFinished {
                time: t + 50_000,
                command: "a.exe".into(),
            },
            BootEvent::AppStarted {
                time: t + 50_000,
                command: "a.exe".into(),
            },
            BootEvent::SignedIn { time: t + 30_000 },
            BootEvent::SignInReady { time: t + 30_000 },
            BootEvent::KernelStart { time: t },
        ];
        let b = &assemble(&events)[0];
        assert_eq!(b.signed_in, Some(t + 30_000));
        assert_eq!(b.apps.len(), 1);
        assert_eq!(b.apps[0].ms(), 0);
    }

    #[test]
    fn system_times() {
        assert_eq!(parse_system_time("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_system_time("1970-01-01T00:00:01Z"), Some(1000));
        assert_eq!(
            parse_system_time("2026-12-09T05:08:41.7241234Z"),
            Some(T + 8)
        );
        assert_eq!(parse_system_time("2026-12-09T05:08:41.7"), None);
        assert_eq!(parse_system_time("2026-13-09T05:08:41Z"), None);
    }

    #[test]
    fn exe_names_from_logged_commands() {
        assert_eq!(exe_name("tray_helper.exe\" --minimized"), "tray_helper.exe");
        assert_eq!(exe_name("\"C:\\Program Files\\A\\App.EXE\" /x"), "App.EXE");
        assert_eq!(exe_name("OneDrive.exe\" /background"), "OneDrive.exe");
        assert_eq!(exe_name("script.cmd"), "script.cmd");
    }

    #[test]
    fn saved_text_round_trips_and_merges() {
        let boots = assemble(&day());
        let text = to_text(&boots);
        assert_eq!(from_text(&text), boots);
        // Older saved detail is kept when the logs have lost it.
        let mut thin = boots.clone();
        thin[0].apps.clear();
        let merged = merge(boots.clone(), thin, 100);
        assert_eq!(merged, boots);
        // New starts are added and the oldest dropped beyond the limit.
        let mut later = boots[0].clone();
        later.start += 86_400_000;
        let merged = merge(boots.clone(), vec![later.clone()], 1);
        assert_eq!(merged, vec![later]);
        assert!(from_text("garbage\nB\tx\n").is_empty());
    }

    #[test]
    fn times_that_make_no_sense_are_dropped() {
        let start: Millis = 1_765_000_000_000; // December 2025
        let text = format!(
            "B\t{start}\t0\t4000\t{}\t{}\t{}\n\
             A\t{}\t{}\tGood\tgood.exe\n\
             A\t{}\t{}\tBackwards\tx.exe\n\
             A\t{}\t{}\tForever\ty.exe\n\
             B\t{}\t0\t\t\t\t\n\
             B\t-5\t0\t\t\t\t\n",
            start + 20_000,
            start + 25_000,
            i64::MAX,
            start + 30_000,
            start + 31_000,
            start + 40_000,
            start + 39_000,
            start + 41_000,
            i64::MAX,
            i64::MAX,
        );
        let boots = from_text(&text);
        assert_eq!(boots.len(), 1, "only the first start is plausible");
        let b = &boots[0];
        assert_eq!(b.sign_in_ready, Some(start + 20_000));
        assert_eq!(b.taskbar_ready, None, "a time centuries away is dropped");
        assert_eq!(b.apps.len(), 1);
        assert_eq!(b.apps[0].name, "Good");
        // Older files have no command column.
        let old =
            "B\t1765000000000\t0\t-\t-\t-\t-\nA\t1765000000010\t1765000000020\tOneDrive.exe\n";
        assert_eq!(from_text(old)[0].apps[0].command, "OneDrive.exe");
    }

    #[test]
    fn usual_times_compare_starts_of_the_same_kind() {
        let mut boots = Vec::new();
        for (i, (kind, ms)) in [
            (BootKind::Cold, 30_000),
            (BootKind::FastStartup, 10_000),
            (BootKind::Cold, 34_000),
            (BootKind::Cold, 32_000),
            (BootKind::Cold, 50_000),
        ]
        .into_iter()
        .enumerate()
        {
            boots.push(Boot {
                start: i as Millis * 1000,
                kind,
                firmware_ms: Some(0),
                sign_in_ready: Some(i as Millis * 1000 + ms),
                ..Default::default()
            });
        }
        assert_eq!(usual(&boots, 4, 10, Boot::boot_ms), Some(32_000));
        assert_eq!(usual(&boots, 0, 10, Boot::boot_ms), None);
        assert_eq!(median(&mut [3, 1, 2, 4]), Some(2));
    }
}
