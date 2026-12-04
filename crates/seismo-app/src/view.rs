//! Turns grouped processes into the rows and traces the live view shows. Pure functions,
//! so the view logic is tested without a window.

use std::collections::{HashSet, VecDeque};

use seismo_core::format;
use seismo_core::group::AppGroup;
use seismo_core::protect::{Protection, ProtectionInput, protection};

/// Seconds of history the strips show.
pub const HISTORY: usize = 60;

/// CPU share at which a row is drawn in red ink.
const HOT_CPU: f64 = 25.0;

/// One table line, before it is handed to Slint.
#[derive(Clone, Debug, PartialEq)]
pub struct RowModel {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub procs: String,
    pub cpu: String,
    pub cpu_share: f32,
    pub memory: String,
    pub io: String,
    pub hot: bool,
    pub child: bool,
    pub expandable: bool,
    pub expanded: bool,
    pub protected: bool,
    pub summary: String,
}

/// What the rows need to know to mark protected processes.
pub struct Context<'a> {
    pub own_pid: u32,
    pub windows_dir: &'a str,
}

fn is_blocked(pid: u32, name: &str, ctx: &Context<'_>) -> bool {
    let input = ProtectionInput {
        pid,
        name,
        exe_path: None,
        is_critical: None,
        own_pid: ctx.own_pid,
        windows_dir: ctx.windows_dir,
    };
    matches!(protection(&input), Protection::Blocked(_))
}

/// Builds the rows: each group, followed by its processes when it is expanded.
pub fn rows(groups: &[AppGroup], expanded: &HashSet<String>, ctx: &Context<'_>) -> Vec<RowModel> {
    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        let is_expanded = expanded.contains(&g.id) && g.members.len() > 1;
        let protected = g
            .members
            .iter()
            .any(|m| is_blocked(m.key.pid, &m.name, ctx));
        let procs = g.members.len();
        out.push(RowModel {
            id: g.id.clone(),
            title: g.title.clone(),
            subtitle: g.subtitle.clone().unwrap_or_default(),
            procs: procs.to_string(),
            cpu: format::percent(g.cpu_percent),
            cpu_share: g.cpu_percent as f32,
            memory: format::memory(g.memory),
            io: format::rate(g.io_per_sec),
            hot: g.cpu_percent >= HOT_CPU,
            child: false,
            expandable: procs > 1,
            expanded: is_expanded,
            protected,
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
        if is_expanded {
            for m in &g.members {
                out.push(RowModel {
                    id: format!("pid:{}:{}", m.key.pid, m.key.create_time),
                    title: format!("{} · PID {}", m.name, m.key.pid),
                    subtitle: String::new(),
                    procs: String::new(),
                    cpu: format::percent(m.cpu_percent),
                    cpu_share: m.cpu_percent as f32,
                    memory: format::memory(m.memory),
                    io: format::rate(m.io_per_sec),
                    hot: m.cpu_percent >= HOT_CPU,
                    child: true,
                    expandable: false,
                    expanded: false,
                    protected: is_blocked(m.key.pid, &m.name, ctx),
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
    }
    out
}

/// Row heights in the table, in logical pixels; they must match `ui/table.slint`.
const GROUP_ROW: f32 = 30.0;
const CHILD_ROW: f32 = 26.0;

/// The id, top and bottom of every row, so the UI can scroll a row into view.
pub fn layout(rows: &[RowModel]) -> Vec<(String, f32, f32)> {
    let mut top = 0.0;
    rows.iter()
        .map(|r| {
            let h = if r.child { CHILD_ROW } else { GROUP_ROW };
            let entry = (r.id.clone(), top, top + h);
            top += h;
            entry
        })
        .collect()
}

/// The id of the row `delta` rows away from `selected`, staying inside the list. With no
/// selection, moving down selects the first row and moving up the last.
pub fn step(layout: &[(String, f32, f32)], selected: &str, delta: i32) -> Option<String> {
    if layout.is_empty() {
        return None;
    }
    let last = layout.len() as i64 - 1;
    let next = match layout.iter().position(|(id, _, _)| id == selected) {
        Some(i) => (i as i64 + i64::from(delta)).clamp(0, last),
        None if delta < 0 => last,
        None => 0,
    };
    Some(layout[next as usize].0.clone())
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
    use seismo_core::group::Member;
    use seismo_core::process::ProcessKey;

    fn member(pid: u32, name: &str, cpu: f64) -> Member {
        Member {
            key: ProcessKey {
                pid,
                create_time: 1,
            },
            name: name.into(),
            cpu_percent: cpu,
            memory: 1_048_576 * 100,
            io_per_sec: 0.0,
        }
    }

    fn group(id: &str, title: &str, members: Vec<Member>) -> AppGroup {
        AppGroup {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            image_name: members[0].name.clone(),
            cpu_percent: members.iter().map(|m| m.cpu_percent).sum(),
            memory: members.iter().map(|m| m.memory).sum(),
            io_per_sec: 0.0,
            members,
        }
    }

    const CTX: Context<'static> = Context {
        own_pid: 1,
        windows_dir: r"C:\Windows",
    };

    #[test]
    fn expanded_groups_list_their_processes() {
        let gs = vec![group(
            "app:chrome.exe",
            "Google Chrome",
            vec![
                member(10, "chrome.exe", 20.0),
                member(11, "chrome.exe", 6.0),
            ],
        )];
        let collapsed = rows(&gs, &HashSet::new(), &CTX);
        assert_eq!(collapsed.len(), 1);
        assert!(collapsed[0].expandable && !collapsed[0].expanded);
        assert!(collapsed[0].hot, "26% is drawn in red");
        assert_eq!(collapsed[0].memory, "200 MB");

        let open = rows(&gs, &HashSet::from(["app:chrome.exe".to_string()]), &CTX);
        assert_eq!(open.len(), 3);
        assert!(open[1].child && open[1].title == "chrome.exe · PID 10");
        assert!(!open[2].hot);
    }

    #[test]
    fn single_process_groups_do_not_expand() {
        let gs = vec![group("app:a.exe", "A", vec![member(10, "a.exe", 1.0)])];
        let r = rows(&gs, &HashSet::from(["app:a.exe".to_string()]), &CTX);
        assert_eq!(r.len(), 1);
        assert!(!r[0].expandable && !r[0].expanded);
        assert!(r[0].summary.contains("1 process,"));
    }

    #[test]
    fn groups_with_a_critical_process_show_the_shield() {
        let gs = vec![
            group("app:system", "System", vec![member(4, "System", 0.5)]),
            group("app:a.exe", "A", vec![member(10, "a.exe", 1.0)]),
        ];
        let r = rows(&gs, &HashSet::new(), &CTX);
        assert!(r[0].protected && r[0].summary.ends_with(", protected"));
        assert!(!r[1].protected);
    }

    #[test]
    fn layout_and_keyboard_steps_follow_the_rows() {
        let gs = vec![
            group(
                "app:a.exe",
                "A",
                vec![member(10, "a.exe", 1.0), member(11, "a.exe", 1.0)],
            ),
            group("app:b.exe", "B", vec![member(20, "b.exe", 1.0)]),
        ];
        let r = rows(&gs, &HashSet::from(["app:a.exe".to_string()]), &CTX);
        let l = layout(&r);
        assert_eq!(l.len(), 4);
        assert_eq!((l[1].1, l[1].2), (30.0, 56.0), "child rows are 26 px tall");
        assert_eq!(l[3].2, 112.0);
        assert_eq!(step(&l, "app:a.exe", 1).as_deref(), Some("pid:10:1"));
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
