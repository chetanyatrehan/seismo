//! Seismo, a fast task manager for Windows.
//!
//! This file connects the Slint UI (`ui/*.slint`) to the collector: it samples once per
//! second, turns the samples into rows and traces (`view.rs`), and handles the UI's
//! callbacks for filtering, sorting, selecting and expanding rows.

// Release builds are GUI apps, so Windows does not open a console window next to them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod end_task;
mod view;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use seismo_collect::Collector;
use seismo_collect::actions::{EndError, end_process};
use seismo_collect::details::exe_path;
use seismo_collect::system::{MemoryStatus, local_clock, memory_status};
use seismo_core::end::{PlanContext, plan, with_descendants};
use seismo_core::format;
use seismo_core::group::{AppGroup, SortBy, group_processes, matches_filter, sort_groups};
use seismo_core::process::{ProcessKey, Snapshot};
use seismo_core::rate::{process_rates, system_cpu_percent};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use view::{Context, RowModel, Trace};

/// Rust code generated from `ui/*.slint` by `build.rs`. It is not written by hand, so the
/// workspace lints that guard hand-written code do not apply to it.
mod ui {
    #![allow(
        clippy::all,
        clippy::todo,
        clippy::undocumented_unsafe_blocks,
        clippy::multiple_unsafe_ops_per_block
    )]
    slint::include_modules!();
}
use ui::{Column, MainWindow, Row, StripData};

/// Everything the live view remembers between samples.
struct State {
    collector: Collector,
    previous: Option<Snapshot>,
    current: Option<Snapshot>,
    memory: MemoryStatus,
    cpu: Trace,
    mem: Trace,
    io: Trace,
    sort: SortBy,
    descending: bool,
    filter: String,
    expanded: HashSet<String>,
    selected: String,
    rows: Rc<VecModel<Row>>,
    strips: Rc<VecModel<StripData>>,
    /// The rows as last shown, filtered and sorted.
    groups: Vec<AppGroup>,
    /// Id, top and bottom of every row as last shown, for keyboard movement.
    layout: Vec<(String, f32, f32)>,
    /// What the open confirmation would end: a name and the processes, in order.
    pending: Option<(String, Vec<ProcessKey>)>,
    /// A message for the status bar, with the time it was set.
    message: Option<(String, Instant)>,
}

/// How long a result message stays in the status bar.
const MESSAGE_FOR: Duration = Duration::from_secs(8);

impl State {
    fn new() -> Self {
        Self {
            collector: Collector::new(),
            previous: None,
            current: None,
            memory: MemoryStatus::default(),
            cpu: Trace::default(),
            mem: Trace::default(),
            io: Trace::default(),
            sort: SortBy::Cpu,
            descending: true,
            filter: String::new(),
            expanded: HashSet::new(),
            selected: String::new(),
            rows: Rc::new(VecModel::default()),
            strips: Rc::new(VecModel::default()),
            groups: Vec::new(),
            layout: Vec::new(),
            pending: None,
            message: None,
        }
    }

    /// Takes a new sample and updates the traces.
    fn sample(&mut self) {
        let Ok(snapshot) = self.collector.sample() else {
            return;
        };
        if let Ok(m) = memory_status() {
            self.memory = m;
        }
        if let Some(current) = &self.current {
            self.cpu
                .push(system_cpu_percent(current.system, snapshot.system));
            let rates = process_rates(current, &snapshot);
            let io: f64 = rates
                .values()
                .map(|r| r.io_read_per_sec + r.io_write_per_sec + r.io_other_per_sec)
                .sum();
            self.io.push(io);
        }
        if self.memory.total > 0 {
            self.mem
                .push(self.memory.used() as f64 / self.memory.total as f64 * 100.0);
        }
        self.previous = self.current.replace(snapshot);
    }

    /// Rebuilds the rows and strips from the latest two samples and pushes them to the UI.
    fn render(&mut self, ui: &MainWindow) {
        let Some(current) = &self.current else { return };
        let rates = match &self.previous {
            Some(previous) => process_rates(previous, current),
            None => Default::default(),
        };
        let mut groups = group_processes(&current.processes, &rates, self.collector.labels());
        groups.retain(|g| matches_filter(g, &self.filter));
        sort_groups(&mut groups, self.sort, self.descending);
        let ctx = Context {
            own_pid: std::process::id(),
            windows_dir: self.collector.windows_dir(),
        };
        let models = view::rows(&groups, &self.expanded, &ctx);
        self.layout = view::layout(&models);
        self.rows
            .set_vec(models.into_iter().map(to_slint_row).collect::<Vec<Row>>());

        let (cpu_path, cpu_pen) = self.cpu.path(100.0);
        let (mem_path, mem_pen) = self.mem.path(100.0);
        // I/O has no fixed maximum: scale to the busiest second shown, at least 1 MB/s.
        let (io_path, io_pen) = self.io.path(self.io.max().max(1_048_576.0));
        let gb = |bytes: u64| format!("{:.1}", bytes as f64 / 1_073_741_824.0);
        let (value, unit) = split_unit(&format::rate(self.io.last()));
        self.strips.set_vec(vec![
            strip(
                "CPU",
                format!("{:.0}", self.cpu.last()),
                "%",
                format!("{} logical CPUs", current.logical_cpus),
                cpu_path,
                cpu_pen,
            ),
            strip(
                "MEMORY",
                gb(self.memory.used()),
                &format!("/ {} GB", gb(self.memory.total)),
                format!(
                    "commit {} / {} GB",
                    gb(self.memory.commit_used),
                    gb(self.memory.commit_limit)
                ),
                mem_path,
                mem_pen,
            ),
            strip(
                "I/O",
                value,
                &unit,
                "all processes · reads and writes".into(),
                io_path,
                io_pen,
            ),
        ]);

        let me = current
            .processes
            .iter()
            .find(|p| p.pid == std::process::id());
        let my_cpu = me
            .and_then(|p| rates.get(&p.key()))
            .map_or(0.0, |r| r.cpu_percent);
        let my_memory = me.map_or(0, |p| p.private_working_set);
        ui.set_clock(local_clock().into());
        let left = match &self.message {
            Some((text, at)) if at.elapsed() < MESSAGE_FOR => text.clone(),
            _ => "I/O counts all reads and writes, including network and devices.".to_string(),
        };
        ui.set_status_left(left.into());
        ui.set_status_right(
            format!(
                "{} processes · {} apps shown · Seismo {} · {}",
                current.processes.len(),
                groups.len(),
                format::memory(my_memory),
                format::percent(my_cpu)
            )
            .into(),
        );
        ui.set_selected_id(self.selected.as_str().into());
        ui.set_sort_column(column_of(self.sort));
        ui.set_sort_descending(self.descending);
        self.groups = groups;
    }

    /// The selected row as a name and its processes; with `tree`, also everything they
    /// started, children first.
    fn selected_targets(&self, tree: bool) -> Option<(String, Vec<ProcessKey>)> {
        let current = self.current.as_ref()?;
        let (name, roots) = if let Some(rest) = self.selected.strip_prefix("pid:") {
            let (pid, created) = rest.split_once(':')?;
            let key = ProcessKey {
                pid: pid.parse().ok()?,
                create_time: created.parse().ok()?,
            };
            let name = current
                .processes
                .iter()
                .find(|p| p.key() == key)?
                .name
                .clone();
            (name, vec![key])
        } else {
            let g = self.groups.iter().find(|g| g.id == self.selected)?;
            (g.title.clone(), g.members.iter().map(|m| m.key).collect())
        };
        let keys = if tree {
            with_descendants(&current.processes, &roots)
        } else {
            roots
        };
        Some((name, keys))
    }

    /// Opens the confirmation for the selected row.
    fn request_end(&mut self, ui: &MainWindow, tree: bool) {
        let Some((name, keys)) = self.selected_targets(tree) else {
            return;
        };
        let Some(current) = &self.current else { return };
        let lookup = |pid| exe_path(pid);
        let ctx = PlanContext {
            own_pid: std::process::id(),
            windows_dir: self.collector.windows_dir(),
            exe_path: &lookup,
        };
        let plan = plan(&current.processes, &keys, &ctx);
        let d = end_task::dialog(&name, &plan, tree);
        ui.set_dialog_title(d.title.into());
        ui.set_dialog_body(d.body.into());
        ui.set_dialog_details(d.details.into());
        ui.set_dialog_caution(d.caution.into());
        ui.set_dialog_confirm_text(d.confirm_text.into());
        ui.set_dialog_can_confirm(d.can_confirm);
        ui.set_dialog_visible(true);
        self.pending = d
            .can_confirm
            .then(|| (name, plan.to_end.iter().map(|t| t.key).collect()));
    }

    /// Ends what the confirmation listed, then samples again so the rows update at once.
    fn confirm_end(&mut self, ui: &MainWindow) {
        ui.set_dialog_visible(false);
        let Some((name, keys)) = self.pending.take() else {
            return;
        };
        let mut outcome = end_task::Outcome::default();
        for key in keys {
            match end_process(key) {
                Ok(()) => outcome.ended += 1,
                Err(EndError::Exited) => outcome.already_gone += 1,
                Err(EndError::NeedsAdmin) => outcome.needs_admin += 1,
                Err(EndError::Failed(_)) => outcome.failed += 1,
            }
        }
        self.message = Some((end_task::message(&name, outcome), Instant::now()));
        self.sample();
        self.render(ui);
    }

    fn cancel_end(&mut self, ui: &MainWindow) {
        self.pending = None;
        ui.set_dialog_visible(false);
    }

    /// Moves the selection with the arrow keys and scrolls it into view.
    fn move_selection(&mut self, ui: &MainWindow, delta: i32) {
        let Some(id) = view::step(&self.layout, &self.selected, delta) else {
            return;
        };
        if let Some((_, top, bottom)) = self.layout.iter().find(|(i, _, _)| *i == id) {
            ui.invoke_ensure_row_visible(*top, *bottom);
        }
        ui.set_selected_id(id.as_str().into());
        self.selected = id;
    }
}

fn strip(
    label: &str,
    value: String,
    unit: &str,
    detail: String,
    trace: String,
    pen: f32,
) -> StripData {
    StripData {
        label: label.into(),
        value: value.into(),
        unit: unit.into(),
        detail: detail.into(),
        trace: trace.into(),
        pen,
    }
}

/// "18.2 MB/s" -> ("18.2", "MB/s").
fn split_unit(text: &str) -> (String, String) {
    match text.split_once(' ') {
        Some((v, u)) => (v.to_string(), u.to_string()),
        None => (text.to_string(), String::new()),
    }
}

fn to_slint_row(r: RowModel) -> Row {
    Row {
        id: r.id.into(),
        title: r.title.into(),
        subtitle: r.subtitle.into(),
        procs: r.procs.into(),
        cpu: r.cpu.into(),
        cpu_share: r.cpu_share,
        memory: r.memory.into(),
        io: r.io.into(),
        hot: r.hot,
        child: r.child,
        expandable: r.expandable,
        expanded: r.expanded,
        protected: r.protected,
        summary: r.summary.into(),
    }
}

fn column_of(by: SortBy) -> Column {
    match by {
        SortBy::Name => Column::Name,
        SortBy::Processes => Column::Procs,
        SortBy::Cpu => Column::Cpu,
        SortBy::Memory => Column::Memory,
        SortBy::Io => Column::Io,
    }
}

fn sort_of(column: Column) -> SortBy {
    match column {
        Column::Name => SortBy::Name,
        Column::Procs => SortBy::Processes,
        Column::Cpu => SortBy::Cpu,
        Column::Memory => SortBy::Memory,
        Column::Io => SortBy::Io,
    }
}

/// Writes start-up milestones, in ms since the process was created, to the file named by
/// the `SEISMO_STARTUP_LOG` environment variable. Does nothing when it is not set.
fn startup_mark(label: &str) {
    use std::io::Write as _;
    let Some(path) = std::env::var_os("SEISMO_STARTUP_LOG") else {
        return;
    };
    let ms = seismo_collect::system::ms_since_process_start();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{ms:8.1} ms  {label}");
    }
}

fn main() -> Result<(), slint::PlatformError> {
    startup_mark("main started");
    let ui = MainWindow::new()?;
    startup_mark("window created");
    let state = Rc::new(RefCell::new(State::new()));
    {
        let s = state.borrow();
        ui.set_rows(ModelRc::from(s.rows.clone()));
        ui.set_strips(ModelRc::from(s.strips.clone()));
    }
    // The first frame shows real rows: one sample now, rates from the next one.
    {
        let mut s = state.borrow_mut();
        s.sample();
        startup_mark("first sample taken");
        s.render(&ui);
        startup_mark("first rows set");
    }
    Timer::single_shot(Duration::ZERO, || startup_mark("event loop running"));

    // Friendly app names and service names need a process handle per app, about 30 ms in
    // total, so they are looked up after the window is on screen.
    let weak = ui.as_weak();
    let st = state.clone();
    Timer::single_shot(Duration::from_millis(300), move || {
        let mut s = st.borrow_mut();
        if let Some(snapshot) = s.current.clone() {
            s.collector.refresh_labels(&snapshot);
        }
        if let Some(ui) = weak.upgrade() {
            s.render(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    let ticker = Timer::default();
    ticker.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        let mut s = st.borrow_mut();
        s.sample();
        if let Some(snapshot) = s.current.clone() {
            s.collector.refresh_labels(&snapshot);
        }
        if let Some(ui) = weak.upgrade() {
            s.render(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_filter_changed(move |text: SharedString| {
        let mut s = st.borrow_mut();
        s.filter = text.to_string();
        if let Some(ui) = weak.upgrade() {
            s.render(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_sort(move |column| {
        let mut s = st.borrow_mut();
        let by = sort_of(column);
        if s.sort == by {
            s.descending = !s.descending;
        } else {
            s.sort = by;
            // Names read best A to Z; numbers biggest first.
            s.descending = by != SortBy::Name;
        }
        if let Some(ui) = weak.upgrade() {
            s.render(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_select(move |id| {
        let mut s = st.borrow_mut();
        s.selected = id.to_string();
        if let Some(ui) = weak.upgrade() {
            ui.set_selected_id(id);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_toggle(move |id| {
        let mut s = st.borrow_mut();
        let id = id.to_string();
        if !s.expanded.remove(&id) {
            s.expanded.insert(id);
        }
        if let Some(ui) = weak.upgrade() {
            s.render(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_request_end(move |tree| {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().request_end(&ui, tree);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_confirm_end(move || {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().confirm_end(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_cancel_end(move || {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().cancel_end(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_move_selection(move |delta| {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().move_selection(&ui, delta);
        }
    });

    ui.run()
}
