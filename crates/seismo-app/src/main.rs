//! Seismo, a fast task manager for Windows.
//!
//! This file connects the Slint UI (`ui/*.slint`) to the collector: it samples once per
//! second, turns the samples into rows and traces (`view.rs`), and handles the UI's
//! callbacks for filtering, sorting, selecting and expanding rows.

// Release builds are GUI apps, so Windows does not open a console window next to them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod view;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use seismo_collect::Collector;
use seismo_collect::system::{MemoryStatus, local_clock, memory_status};
use seismo_core::format;
use seismo_core::group::{SortBy, group_processes, matches_filter, sort_groups};
use seismo_core::process::Snapshot;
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
}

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
    fn render(&self, ui: &MainWindow) {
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
        let rows: Vec<Row> = view::rows(&groups, &self.expanded, &ctx)
            .into_iter()
            .map(to_slint_row)
            .collect();
        self.rows.set_vec(rows);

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
        ui.set_status_left(
            "I/O counts all reads and writes, including network and devices.".into(),
        );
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

    ui.run()
}
