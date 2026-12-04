//! Turns grouped processes into the rows and traces the live view shows. Pure functions,
//! so the view logic is tested without a window.

use std::collections::{HashSet, VecDeque};

use seismo_core::format;
use seismo_core::group::{AppGroup, Member, Section};
use seismo_core::protect::{Protection, ProtectionInput, protection};

/// Seconds of history the strips show.
pub const HISTORY: usize = 60;

/// CPU share at which a row is drawn in red ink.
const HOT_CPU: f64 = 25.0;

/// Load at which a cell's heat shading is at full strength.
const FULL_CPU: f64 = 25.0;
const FULL_MEMORY_SHARE: f64 = 0.10;
const FULL_IO: f64 = 20.0 * 1_048_576.0;
const FULL_GPU: f64 = 50.0;

/// One table line, before it is handed to Slint.
#[derive(Clone, Debug, PartialEq)]
pub struct RowModel {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub cpu: String,
    pub cpu_heat: f32,
    pub memory: String,
    pub mem_heat: f32,
    /// Reads and writes per second.
    pub disk: String,
    pub disk_heat: f32,
    pub gpu: String,
    pub gpu_heat: f32,
    pub hot: bool,
    /// A section title such as "Apps (3)", not an app.
    pub header: bool,
    pub child: bool,
    pub expandable: bool,
    pub expanded: bool,
    pub protected: bool,
    pub has_path: bool,
    /// The exe whose icon the row shows, if known.
    pub icon_path: Option<String>,
    /// A Windows service host, shown with a gear when it has no icon.
    pub service: bool,
    pub summary: String,
}

impl RowModel {
    fn section(section: Section, count: usize) -> Self {
        Self {
            id: format!("section:{}", section.title()),
            title: format!("{} ({count})", section.title()),
            subtitle: String::new(),
            cpu: String::new(),
            cpu_heat: 0.0,
            memory: String::new(),
            mem_heat: 0.0,
            disk: String::new(),
            disk_heat: 0.0,
            gpu: String::new(),
            gpu_heat: 0.0,
            hot: false,
            header: true,
            child: false,
            expandable: false,
            expanded: false,
            protected: false,
            has_path: false,
            icon_path: None,
            service: false,
            summary: format!("{}, {count} rows", section.title()),
        }
    }
}

/// What the rows need to know beyond the groups.
pub struct Context<'a> {
    pub own_pid: u32,
    pub windows_dir: &'a str,
    /// Installed memory in bytes, to shade memory use.
    pub total_memory: u64,
}

fn heat(value: f64, full: f64) -> f32 {
    if full <= 0.0 {
        0.0
    } else {
        (value / full).clamp(0.0, 1.0) as f32
    }
}

fn is_blocked(m: &Member, ctx: &Context<'_>) -> bool {
    let input = ProtectionInput {
        pid: m.key.pid,
        name: &m.name,
        exe_path: m.path.as_deref(),
        is_critical: None,
        own_pid: ctx.own_pid,
        windows_dir: ctx.windows_dir,
    };
    matches!(protection(&input), Protection::Blocked(_))
}

/// Builds the rows: a title for each non-empty section, then its groups in the given order,
/// each followed by its processes when it is expanded.
pub fn rows(groups: &[AppGroup], expanded: &HashSet<String>, ctx: &Context<'_>) -> Vec<RowModel> {
    let mem_full = ctx.total_memory as f64 * FULL_MEMORY_SHARE;
    let mut out = Vec::with_capacity(groups.len() + 3);
    for section in Section::ALL {
        let in_section: Vec<&AppGroup> = groups.iter().filter(|g| g.section == section).collect();
        if in_section.is_empty() {
            continue;
        }
        out.push(RowModel::section(section, in_section.len()));
        for g in in_section {
            push_group(&mut out, g, expanded, ctx, mem_full);
        }
    }
    out
}

fn push_group(
    out: &mut Vec<RowModel>,
    g: &AppGroup,
    expanded: &HashSet<String>,
    ctx: &Context<'_>,
    mem_full: f64,
) {
    let is_expanded = expanded.contains(&g.id) && g.members.len() > 1;
    let protected = g.members.iter().any(|m| is_blocked(m, ctx));
    let procs = g.members.len();
    out.push(RowModel {
        id: g.id.clone(),
        title: if procs > 1 {
            format!("{} ({procs})", g.title)
        } else {
            g.title.clone()
        },
        subtitle: g.subtitle.clone().unwrap_or_default(),
        cpu: format::percent(g.cpu_percent),
        cpu_heat: heat(g.cpu_percent, FULL_CPU),
        memory: format::memory(g.memory),
        mem_heat: heat(g.memory as f64, mem_full),
        disk: format::rate(g.io_per_sec),
        disk_heat: heat(g.io_per_sec, FULL_IO),
        gpu: format::percent(g.gpu_percent),
        gpu_heat: heat(g.gpu_percent, FULL_GPU),
        hot: g.cpu_percent >= HOT_CPU,
        header: false,
        child: false,
        expandable: procs > 1,
        expanded: is_expanded,
        protected,
        has_path: g.members.iter().any(|m| m.path.is_some()),
        icon_path: g.members.iter().find_map(|m| m.path.clone()),
        service: g.image_name.eq_ignore_ascii_case("svchost.exe"),
        summary: format!(
            "{}, {} {}, CPU {}, memory {}{}",
            g.title,
            procs,
            if procs == 1 { "process" } else { "processes" },
            format::percent(g.cpu_percent),
            format::memory(g.memory),
            if protected { ", protected" } else { "" }
        ),
    });
    if !is_expanded {
        return;
    }
    for m in &g.members {
        out.push(RowModel {
            id: process_id(m),
            title: format!("{} · PID {}", m.name, m.key.pid),
            subtitle: String::new(),
            cpu: format::percent(m.cpu_percent),
            cpu_heat: heat(m.cpu_percent, FULL_CPU),
            memory: format::memory(m.memory),
            mem_heat: heat(m.memory as f64, mem_full),
            disk: format::rate(m.io_per_sec),
            disk_heat: heat(m.io_per_sec, FULL_IO),
            gpu: format::percent(m.gpu_percent),
            gpu_heat: heat(m.gpu_percent, FULL_GPU),
            hot: m.cpu_percent >= HOT_CPU,
            header: false,
            child: true,
            expandable: false,
            expanded: false,
            protected: is_blocked(m, ctx),
            has_path: m.path.is_some(),
            icon_path: m.path.clone(),
            service: m.name.eq_ignore_ascii_case("svchost.exe"),
            summary: format!(
                "Process {}, ID {}, CPU {}, memory {}",
                m.name,
                m.key.pid,
                format::percent(m.cpu_percent),
                format::memory(m.memory)
            ),
        });
    }
}

/// The row id of a single process: `pid:<pid>:<creation time>`.
pub fn process_id(m: &Member) -> String {
    format!("pid:{}:{}", m.key.pid, m.key.create_time)
}

/// Row heights in the table, in logical pixels; they must match `ui/table.slint`.
const SECTION_ROW: f32 = 36.0;
const GROUP_ROW: f32 = 30.0;
const CHILD_ROW: f32 = 26.0;

/// One row's id, top and bottom, and whether it can be selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub top: f32,
    pub bottom: f32,
    pub selectable: bool,
}

/// The position of every row, so the UI can scroll a row into view.
pub fn layout(rows: &[RowModel]) -> Vec<Slot> {
    let mut top = 0.0;
    rows.iter()
        .map(|r| {
            let h = if r.header {
                SECTION_ROW
            } else if r.child {
                CHILD_ROW
            } else {
                GROUP_ROW
            };
            let slot = Slot {
                id: r.id.clone(),
                top,
                bottom: top + h,
                selectable: !r.header,
            };
            top += h;
            slot
        })
        .collect()
}

/// The id of the selectable row `delta` rows away from `selected`, staying inside the list
/// and skipping section titles. With no selection, down selects the first row and up the last.
pub fn step(layout: &[Slot], selected: &str, delta: i32) -> Option<String> {
    let rows: Vec<&Slot> = layout.iter().filter(|s| s.selectable).collect();
    if rows.is_empty() {
        return None;
    }
    let last = rows.len() as i64 - 1;
    let next = match rows.iter().position(|s| s.id == selected) {
        Some(i) => (i as i64 + i64::from(delta)).clamp(0, last),
        None if delta < 0 => last,
        None => 0,
    };
    Some(rows[next as usize].id.clone())
}

/// A rolling window of the last [`HISTORY`] values.
#[derive(Clone, Debug)]
pub struct Trace {
    values: VecDeque<f64>,
}

impl Default for Trace {
    fn default() -> Self {
        Self {
            values: VecDeque::from(vec![0.0; HISTORY]),
        }
    }
}

impl Trace {
    pub fn push(&mut self, value: f64) {
        self.values.pop_front();
        self.values.push_back(value);
    }

    pub fn last(&self) -> f64 {
        self.values.back().copied().unwrap_or(0.0)
    }

    pub fn max(&self) -> f64 {
        self.values.iter().copied().fold(0.0, f64::max)
    }

    /// SVG path commands in a 200 x 100 box, scaled so `full` is the top edge. Returns the
    /// path and the height of the last point, 0 to 100.
    pub fn path(&self, full: f64) -> (String, f32) {
        let full = if full > 0.0 { full } else { 1.0 };
        let n = self.values.len().max(2) - 1;
        let mut d = String::with_capacity(self.values.len() * 14);
        let mut last = 0.0;
        for (i, v) in self.values.iter().enumerate() {
            let height = (v / full * 100.0).clamp(0.0, 100.0);
            // Keep the line half a pixel inside the box so it is not clipped at 0 and 100.
            let y = 99.0 - height * 0.98;
            let x = 200.0 * i as f64 / n as f64;
            d.push_str(&format!("{}{x:.1} {y:.1} ", if i == 0 { 'M' } else { 'L' }));
            last = height;
        }
        (d, last as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_core::process::ProcessKey;

    const MB: u64 = 1_048_576;

    fn member(pid: u32, name: &str, cpu: f64) -> Member {
        Member {
            key: ProcessKey {
                pid,
                create_time: 1,
            },
            name: name.into(),
            parent_pid: 1,
            session_id: 1,
            threads: 4,
            handles: 100,
            path: Some(format!(r"C:\Apps\{name}")),
            cpu_percent: cpu,
            memory: 100 * MB,
            io_per_sec: 0.0,
            gpu_percent: 0.0,
        }
    }

    fn group(id: &str, title: &str, section: Section, members: Vec<Member>) -> AppGroup {
        AppGroup {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            image_name: members[0].name.clone(),
            cpu_percent: members.iter().map(|m| m.cpu_percent).sum(),
            memory: members.iter().map(|m| m.memory).sum(),
            io_per_sec: 0.0,
            gpu_percent: members.iter().map(|m| m.gpu_percent).sum(),
            section,
            members,
        }
    }

    const CTX: Context<'static> = Context {
        own_pid: 1,
        windows_dir: r"C:\Windows",
        total_memory: 16 * 1024 * MB,
    };

    #[test]
    fn sections_get_a_title_row_and_keep_their_order() {
        let gs = vec![
            group(
                "app:w.exe",
                "W",
                Section::Windows,
                vec![member(5, "w.exe", 0.0)],
            ),
            group(
                "app:a.exe",
                "A",
                Section::Apps,
                vec![member(10, "a.exe", 1.0)],
            ),
            group(
                "app:b.exe",
                "B",
                Section::Background,
                vec![member(20, "b.exe", 1.0)],
            ),
        ];
        let r = rows(&gs, &HashSet::new(), &CTX);
        let titles: Vec<&str> = r.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Apps (1)",
                "A",
                "Background processes (1)",
                "B",
                "Windows processes (1)",
                "W"
            ]
        );
        assert!(r[0].header && !r[1].header);
    }

    #[test]
    fn empty_sections_are_left_out() {
        let gs = vec![group(
            "app:b.exe",
            "B",
            Section::Background,
            vec![member(20, "b.exe", 1.0)],
        )];
        let r = rows(&gs, &HashSet::new(), &CTX);
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn expanded_groups_list_their_processes() {
        let gs = vec![group(
            "app:chrome.exe",
            "Google Chrome",
            Section::Apps,
            vec![
                member(10, "chrome.exe", 20.0),
                member(11, "chrome.exe", 6.0),
            ],
        )];
        let collapsed = rows(&gs, &HashSet::new(), &CTX);
        assert_eq!(collapsed.len(), 2);
        assert!(collapsed[1].expandable && !collapsed[1].expanded);
        assert!(collapsed[1].hot, "26% is drawn in red");
        assert!(
            (collapsed[1].cpu_heat - 1.0).abs() < 1e-6,
            "25% and up is full heat"
        );

        let open = rows(&gs, &HashSet::from(["app:chrome.exe".to_string()]), &CTX);
        assert_eq!(open.len(), 4);
        assert_eq!(
            open[1].title, "Google Chrome (2)",
            "the process count is part of the title"
        );
        assert!(open[2].child && open[2].title == "chrome.exe · PID 10");
        assert!(open[2].has_path);
    }

    #[test]
    fn heat_scales_with_load() {
        let mut m = member(10, "a.exe", 5.0);
        m.memory = 1024 * MB; // 1 GB of 16 GB: 6.25%, so heat 0.625 of the 10% full mark
        let gs = vec![group("app:a.exe", "A", Section::Apps, vec![m])];
        let r = rows(&gs, &HashSet::new(), &CTX);
        assert!((r[1].cpu_heat - 0.2).abs() < 1e-6);
        assert!((r[1].mem_heat - 0.625).abs() < 1e-6);
        assert_eq!(r[1].disk_heat, 0.0);
    }

    #[test]
    fn groups_with_a_critical_process_show_the_shield() {
        let mut system = member(4, "System", 0.5);
        system.path = None;
        let gs = vec![
            group("app:system", "System", Section::Windows, vec![system]),
            group(
                "app:a.exe",
                "A",
                Section::Apps,
                vec![member(10, "a.exe", 1.0)],
            ),
        ];
        let r = rows(&gs, &HashSet::new(), &CTX);
        let sys = r.iter().find(|r| r.title == "System").unwrap();
        assert!(sys.protected && sys.summary.ends_with(", protected") && !sys.has_path);
        assert!(!r.iter().find(|r| r.title == "A").unwrap().protected);
    }

    #[test]
    fn keyboard_steps_skip_section_titles() {
        let gs = vec![
            group(
                "app:a.exe",
                "A",
                Section::Apps,
                vec![member(10, "a.exe", 1.0), member(11, "a.exe", 1.0)],
            ),
            group(
                "app:b.exe",
                "B",
                Section::Background,
                vec![member(20, "b.exe", 1.0)],
            ),
        ];
        let r = rows(&gs, &HashSet::from(["app:a.exe".to_string()]), &CTX);
        let l = layout(&r);
        assert_eq!(l.len(), 6);
        assert_eq!(
            (l[0].top, l[0].bottom),
            (0.0, 36.0),
            "section rows are 36 px tall"
        );
        assert_eq!(
            (l[2].top, l[2].bottom),
            (66.0, 92.0),
            "child rows are 26 px tall"
        );
        assert_eq!(
            step(&l, "pid:11:1", 1).as_deref(),
            Some("app:b.exe"),
            "jumps over the section title"
        );
        assert_eq!(
            step(&l, "app:b.exe", 1).as_deref(),
            Some("app:b.exe"),
            "stays on the last row"
        );
        assert_eq!(
            step(&l, "app:a.exe", -1).as_deref(),
            Some("app:a.exe"),
            "stays on the first row"
        );
        assert_eq!(step(&l, "", 1).as_deref(), Some("app:a.exe"));
        assert_eq!(step(&l, "", -1).as_deref(), Some("app:b.exe"));
        assert_eq!(step(&[], "", 1), None);
    }

    #[test]
    fn the_trace_scales_to_the_given_maximum() {
        let mut t = Trace::default();
        t.push(50.0);
        let (path, last) = t.path(100.0);
        assert!(path.starts_with("M0.0 99.0 "));
        assert!(path.trim_end().ends_with("L200.0 50.0"));
        assert!((last - 50.0).abs() < 1e-6);
        assert_eq!(t.max(), 50.0);
    }

    #[test]
    fn an_all_zero_trace_does_not_divide_by_zero() {
        let (path, last) = Trace::default().path(0.0);
        assert!(path.contains("L200.0 99.0"));
        assert_eq!(last, 0.0);
    }
}
