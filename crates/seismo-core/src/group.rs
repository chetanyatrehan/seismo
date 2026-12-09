//! Groups processes into the rows of the live view.
//!
//! Rules:
//! - Processes with the same image name form one app: all `chrome.exe` processes are one
//!   "Google Chrome" row.
//! - `svchost.exe` is the exception. Each one hosts different Windows services, so each is
//!   its own row, named after the services it runs: "Service Host: Windows Update".
//! - The System Idle Process (PID 0) is left out: its "CPU use" is the idle time.
//! - When two apps have the same name (two exe files with the same description), each row
//!   shows its exe name under the title, so they can be told apart.
//!
//! Each row also gets a section, like Task Manager: apps with a window on the desktop,
//! background processes, and processes that are part of Windows.

use std::collections::{HashMap, HashSet};

use crate::process::{Pid, ProcessKey, ProcessSample};
use crate::rate::ProcessRates;

/// A Windows service running inside a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// Short name, for example `wuauserv`.
    pub name: String,
    /// Display name, for example `Windows Update`.
    pub display_name: String,
}

/// Extra names the collector looked up, used to label rows.
#[derive(Clone, Debug, Default)]
pub struct Labels {
    /// Services by the PID of the process that hosts them.
    pub services: HashMap<Pid, Vec<Service>>,
    /// Friendly app names by lowercase image name, from the exe's version information,
    /// for example `chrome.exe` -> `Google Chrome`.
    pub descriptions: HashMap<String, String>,
    /// Processes that own a visible window on the desktop.
    pub windowed: HashSet<Pid>,
    /// Exe paths of the processes that could be opened.
    pub paths: HashMap<ProcessKey, String>,
    /// The Windows folder, for example `C:\Windows`.
    pub windows_dir: String,
}

/// The three parts of the table, in the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    /// At least one process has a window on the desktop.
    Apps,
    /// Everything else that is not part of Windows.
    Background,
    /// Every process runs from the Windows folder or is a Windows system process.
    Windows,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Apps, Section::Background, Section::Windows];

    pub fn title(self) -> &'static str {
        match self {
            Section::Apps => "Apps",
            Section::Background => "Background processes",
            Section::Windows => "Windows processes",
        }
    }
}

/// One process inside a group, with its rates.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub key: ProcessKey,
    pub name: String,
    pub parent_pid: Pid,
    pub session_id: u32,
    pub threads: u32,
    pub handles: u32,
    /// Exe path, if the process could be opened.
    pub path: Option<String>,
    pub cpu_percent: f64,
    pub memory: u64,
    /// Bytes read and written per second, by this process, to files, devices and sockets.
    pub io_per_sec: f64,
    pub gpu_percent: f64,
}

/// One row of the live view.
#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    /// Stable across samples, so the UI can keep a row selected or expanded.
    pub id: String,
    pub title: String,
    /// Extra detail shown next to the title, for example the service short names.
    pub subtitle: Option<String>,
    /// The image name shared by the members.
    pub image_name: String,
    pub members: Vec<Member>,
    pub cpu_percent: f64,
    pub memory: u64,
    pub io_per_sec: f64,
    /// Sum of the members' GPU load, at most 100.
    pub gpu_percent: f64,
    pub section: Section,
}

/// Builds the rows. Members are sorted by CPU, busiest first; rows are not sorted (see
/// [`sort_groups`]).
pub fn group_processes(
    processes: &[ProcessSample],
    rates: &HashMap<ProcessKey, ProcessRates>,
    labels: &Labels,
) -> Vec<AppGroup> {
    let mut groups: Vec<AppGroup> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();

    for p in processes.iter().filter(|p| p.pid != 0) {
        let r = rates.get(&p.key()).copied().unwrap_or_default();
        let member = Member {
            key: p.key(),
            name: p.name.clone(),
            parent_pid: p.parent_pid,
            session_id: p.session_id,
            threads: p.threads,
            handles: p.handles,
            path: labels.paths.get(&p.key()).cloned(),
            cpu_percent: r.cpu_percent,
            memory: p.private_working_set,
            // Reads and writes; "other" I/O (device control calls and similar) is left out.
            io_per_sec: r.io_read_per_sec + r.io_write_per_sec,
            gpu_percent: r.gpu_percent,
        };
        let lower = p.name.to_lowercase();
        let (id, title, subtitle) = if lower == "svchost.exe" {
            service_host_label(p, labels)
        } else {
            let title = labels
                .descriptions
                .get(&lower)
                .cloned()
                .unwrap_or_else(|| p.name.clone());
            (format!("app:{lower}"), title, None)
        };
        let i = *index.entry(id.clone()).or_insert_with(|| {
            groups.push(AppGroup {
                id,
                title,
                subtitle,
                image_name: p.name.clone(),
                members: Vec::new(),
                cpu_percent: 0.0,
                memory: 0,
                io_per_sec: 0.0,
                gpu_percent: 0.0,
                section: Section::Background,
            });
            groups.len() - 1
        });
        let g = &mut groups[i];
        g.cpu_percent += member.cpu_percent;
        g.memory += member.memory;
        g.io_per_sec += member.io_per_sec;
        g.gpu_percent = (g.gpu_percent + member.gpu_percent).min(100.0);
        g.members.push(member);
    }

    // Different exe files can carry the same description: XboxService.exe and
    // GameInputRedistService.exe are both "GameInput".
    let mut titles: HashMap<String, usize> = HashMap::new();
    for g in &groups {
        *titles.entry(g.title.to_lowercase()).or_default() += 1;
    }
    for g in &mut groups {
        if g.id.starts_with("app:") && titles[&g.title.to_lowercase()] > 1 {
            g.subtitle = Some(g.image_name.clone());
        }
    }

    for g in &mut groups {
        g.section = section_of(g, labels);
        g.members.sort_by(|a, b| {
            b.cpu_percent
                .total_cmp(&a.cpu_percent)
                .then(b.memory.cmp(&a.memory))
        });
    }
    groups
}

/// Parts of Windows that cannot be opened by a normal user: processes with no exe file, and
/// system processes that run in the user's session under a system account. Only used when
/// the path cannot be read; a readable path outside the Windows folder always wins.
const SYSTEM_WITHOUT_PATH: [&str; 12] = [
    "system",
    "registry",
    "memory compression",
    "secure system",
    "csrss.exe",
    "winlogon.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
];

fn section_of(g: &AppGroup, labels: &Labels) -> Section {
    if g.members
        .iter()
        .any(|m| labels.windowed.contains(&m.key.pid))
    {
        return Section::Apps;
    }
    let windows_dir = format!("{}\\", labels.windows_dir.trim_end_matches('\\')).to_lowercase();
    let part_of_windows = |m: &Member| match &m.path {
        Some(path) => {
            !labels.windows_dir.is_empty() && path.to_lowercase().starts_with(&windows_dir)
        }
        // Not openable: Windows services run in session 0, and a few system processes run in
        // the user's session under a system account.
        None => m.session_id == 0 || SYSTEM_WITHOUT_PATH.contains(&m.name.to_lowercase().as_str()),
    };
    if g.members.iter().all(part_of_windows) {
        Section::Windows
    } else {
        Section::Background
    }
}

fn service_host_label(p: &ProcessSample, labels: &Labels) -> (String, String, Option<String>) {
    let id = format!("svchost:{}:{}", p.pid, p.create_time);
    match labels.services.get(&p.pid).map(Vec::as_slice) {
        Some([first, rest @ ..]) => {
            let title = if rest.is_empty() {
                format!("Service Host: {}", first.display_name)
            } else {
                format!(
                    "Service Host: {} and {} more",
                    first.display_name,
                    rest.len()
                )
            };
            let names = std::iter::once(first)
                .chain(rest)
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            (id, title, Some(names))
        }
        _ => (id, "Service Host".to_string(), None),
    }
}

/// The columns rows can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Cpu,
    Memory,
    Gpu,
}

/// Sorts rows by a column. Ties are broken by title, so the order is stable from one second
/// to the next.
pub fn sort_groups(groups: &mut [AppGroup], by: SortBy, descending: bool) {
    groups.sort_by(|a, b| {
        let primary = match by {
            SortBy::Name => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            SortBy::Cpu => a.cpu_percent.total_cmp(&b.cpu_percent),
            SortBy::Memory => a.memory.cmp(&b.memory),
            SortBy::Gpu => a.gpu_percent.total_cmp(&b.gpu_percent),
        };
        let primary = if descending {
            primary.reverse()
        } else {
            primary
        };
        primary
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// True if a row matches the filter text: a case-insensitive match on the title, image
/// name, service names, or an exact process ID.
pub fn matches_filter(group: &AppGroup, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    if let Ok(pid) = q.parse::<Pid>()
        && group.members.iter().any(|m| m.key.pid == pid)
    {
        return true;
    }
    let q = q.to_lowercase();
    [
        Some(&group.title),
        Some(&group.image_name),
        group.subtitle.as_ref(),
    ]
    .into_iter()
    .flatten()
    .any(|text| text.to_lowercase().contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, name: &str, memory: u64) -> ProcessSample {
        ProcessSample {
            pid,
            name: name.into(),
            create_time: 100 + u64::from(pid),
            private_working_set: memory,
            ..Default::default()
        }
    }

    fn cpu(p: &ProcessSample, percent: f64) -> (ProcessKey, ProcessRates) {
        (
            p.key(),
            ProcessRates {
                cpu_percent: percent,
                ..Default::default()
            },
        )
    }

    fn sample_system() -> (
        Vec<ProcessSample>,
        HashMap<ProcessKey, ProcessRates>,
        Labels,
    ) {
        let ps = vec![
            proc(0, "System Idle Process", 0),
            proc(4, "System", 0),
            proc(100, "chrome.exe", 300),
            proc(101, "chrome.exe", 200),
            proc(102, "CHROME.EXE", 100),
            proc(200, "svchost.exe", 40),
            proc(201, "svchost.exe", 30),
            proc(300, "Code.exe", 500),
        ];
        let rates = HashMap::from([
            cpu(&ps[0], 90.0),
            cpu(&ps[2], 2.0),
            cpu(&ps[3], 5.0),
            cpu(&ps[4], 1.0),
            cpu(&ps[7], 3.0),
        ]);
        let mut labels = Labels::default();
        labels
            .descriptions
            .insert("chrome.exe".into(), "Google Chrome".into());
        labels.services.insert(
            200,
            vec![Service {
                name: "wuauserv".into(),
                display_name: "Windows Update".into(),
            }],
        );
        labels.services.insert(
            201,
            vec![
                Service {
                    name: "Dhcp".into(),
                    display_name: "DHCP Client".into(),
                },
                Service {
                    name: "EventLog".into(),
                    display_name: "Windows Event Log".into(),
                },
            ],
        );
        (ps, rates, labels)
    }

    #[test]
    fn processes_with_the_same_image_name_are_one_app() {
        let (ps, rates, labels) = sample_system();
        let groups = group_processes(&ps, &rates, &labels);
        let chrome = groups
            .iter()
            .find(|g| g.title == "Google Chrome")
            .expect("chrome row");
        assert_eq!(chrome.members.len(), 3, "the name match ignores case");
        assert_eq!(chrome.memory, 600);
        assert!((chrome.cpu_percent - 8.0).abs() < 1e-9);
        assert_eq!(chrome.members[0].key.pid, 101, "members are busiest first");
    }

    #[test]
    fn each_service_host_is_its_own_row_named_after_its_services() {
        let (ps, rates, labels) = sample_system();
        let groups = group_processes(&ps, &rates, &labels);
        let titles: Vec<_> = groups
            .iter()
            .filter(|g| g.image_name == "svchost.exe")
            .map(|g| g.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "Service Host: Windows Update",
                "Service Host: DHCP Client and 1 more"
            ]
        );
        let dhcp = groups
            .iter()
            .find(|g| g.title.starts_with("Service Host: DHCP"))
            .unwrap();
        assert_eq!(dhcp.subtitle.as_deref(), Some("Dhcp, EventLog"));
    }

    #[test]
    fn the_idle_process_is_left_out() {
        let (ps, rates, labels) = sample_system();
        let groups = group_processes(&ps, &rates, &labels);
        assert!(
            groups
                .iter()
                .all(|g| g.members.iter().all(|m| m.key.pid != 0))
        );
        assert_eq!(groups.len(), 5);
    }

    #[test]
    fn apps_without_a_description_use_the_image_name() {
        let (ps, rates, labels) = sample_system();
        let groups = group_processes(&ps, &rates, &labels);
        assert!(groups.iter().any(|g| g.title == "Code.exe"));
    }

    #[test]
    fn apps_with_the_same_name_show_their_exe_name() {
        let ps = vec![
            proc(10, "XboxService.exe", 1),
            proc(11, "GameInputRedistService.exe", 1),
            proc(12, "chrome.exe", 1),
        ];
        let mut labels = Labels::default();
        for exe in ["xboxservice.exe", "gameinputredistservice.exe"] {
            labels.descriptions.insert(exe.into(), "GameInput".into());
        }
        let groups = group_processes(&ps, &HashMap::new(), &labels);
        let subtitle = |image: &str| {
            groups
                .iter()
                .find(|g| g.image_name == image)
                .and_then(|g| g.subtitle.clone())
        };
        assert_eq!(
            subtitle("XboxService.exe").as_deref(),
            Some("XboxService.exe")
        );
        assert_eq!(
            subtitle("GameInputRedistService.exe").as_deref(),
            Some("GameInputRedistService.exe")
        );
        assert_eq!(subtitle("chrome.exe"), None, "unique names get no subtitle");
    }

    #[test]
    fn sorting_by_cpu_puts_the_busiest_first_and_is_stable() {
        let (ps, rates, labels) = sample_system();
        let mut groups = group_processes(&ps, &rates, &labels);
        sort_groups(&mut groups, SortBy::Cpu, true);
        assert_eq!(groups[0].title, "Google Chrome");
        assert_eq!(groups[1].title, "Code.exe");
        let zero: Vec<_> = groups[2..].iter().map(|g| g.title.as_str()).collect();
        let mut sorted = zero.clone();
        sorted.sort();
        assert_eq!(zero, sorted, "equal rows fall back to title order");
    }

    #[test]
    fn sorting_by_name_ignores_case() {
        let (ps, rates, labels) = sample_system();
        let mut groups = group_processes(&ps, &rates, &labels);
        sort_groups(&mut groups, SortBy::Name, false);
        assert_eq!(groups[0].title, "Code.exe");
    }

    #[test]
    fn the_filter_matches_title_image_services_and_pid() {
        let (ps, rates, labels) = sample_system();
        let groups = group_processes(&ps, &rates, &labels);
        let count = |q: &str| groups.iter().filter(|g| matches_filter(g, q)).count();
        assert_eq!(count(""), 5);
        assert_eq!(count("google"), 1);
        assert_eq!(count("CHROME.exe"), 1);
        assert_eq!(count("wuauserv"), 1);
        assert_eq!(count("101"), 1, "a PID finds its row");
        assert_eq!(count("nothing like this"), 0);
    }

    #[test]
    fn rows_are_sorted_into_apps_background_and_windows() {
        let (mut ps, rates, mut labels) = sample_system();
        ps.push(ProcessSample {
            pid: 400,
            name: "updater.exe".into(),
            create_time: 500,
            session_id: 0,
            ..Default::default()
        });
        labels.windows_dir = r"C:\Windows".into();
        labels.windowed.insert(101);
        for p in &ps {
            let path = match p.name.as_str() {
                "svchost.exe" => Some(r"C:\Windows\System32\svchost.exe"),
                "Code.exe" => Some(r"C:\Program Files\Microsoft VS Code\Code.exe"),
                "updater.exe" => Some(r"C:\Program Files\Vendor\updater.exe"),
                _ => None,
            };
            if let Some(path) = path {
                labels.paths.insert(p.key(), path.into());
            }
        }
        let groups = group_processes(&ps, &rates, &labels);
        let section = |title: &str| {
            groups
                .iter()
                .find(|g| g.title.starts_with(title))
                .unwrap()
                .section
        };
        assert_eq!(
            section("Google Chrome"),
            Section::Apps,
            "one chrome process has a window"
        );
        assert_eq!(
            section("Code.exe"),
            Section::Background,
            "no window, not in the Windows folder"
        );
        assert_eq!(
            section("updater.exe"),
            Section::Background,
            "session 0, but its path is outside Windows"
        );
        assert_eq!(section("Service Host: Windows Update"), Section::Windows);
        assert_eq!(
            section("System"),
            Section::Windows,
            "no path and a system name"
        );
        let chrome = groups.iter().find(|g| g.title == "Google Chrome").unwrap();
        assert!(chrome.members.iter().all(|m| m.path.is_none()));
    }
}
