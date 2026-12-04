//! Seismo, a fast task manager for Windows.
//!
//! This file connects the Slint UI (`ui/*.slint`) to the collector: it samples once per
//! second, turns the samples into rows and traces (`view.rs`), and handles the UI's
//! callbacks for filtering, sorting, selecting and expanding rows.

// Release builds are GUI apps, so Windows does not open a console window next to them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod end_task;
mod settings;
mod view;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use seismo_collect::Collector;
use seismo_collect::actions::{EndError, end_process};
use seismo_collect::details::{command_line, exe_path};
use seismo_collect::icons::exe_icon;
use seismo_collect::priority::{Priority, priority_label, set_priority};
use seismo_collect::shell::{copy_text, open_file_location};
use seismo_collect::system::{MemoryStatus, local_clock, local_datetime, memory_status};
use seismo_core::end::{PlanContext, plan, with_descendants};
use seismo_core::format;
use seismo_core::group::{AppGroup, Member, SortBy, group_processes, matches_filter, sort_groups};
use seismo_core::process::{ProcessKey, Snapshot};
use seismo_core::rate::{process_rates, system_cpu_percent};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use settings::{Settings, ThemeChoice};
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
use ui::{Column, Field, MainWindow, Row, StripData, Theme};

/// Everything the live view remembers between samples.
struct State {
    collector: Collector,
    previous: Option<Snapshot>,
    current: Option<Snapshot>,
    memory: MemoryStatus,
    cpu: Trace,
    mem: Trace,
    disk: Trace,
    net: Trace,
    gpu: Trace,
    sort: SortBy,
    descending: bool,
    filter: String,
    expanded: HashSet<String>,
    selected: String,
    rows: Rc<VecModel<Row>>,
    strips: Rc<VecModel<StripData>>,
    /// The rows as last shown, filtered and sorted.
    groups: Vec<AppGroup>,
    /// Position of every row as last shown, for keyboard movement.
    layout: Vec<view::Slot>,
    details: Rc<VecModel<Field>>,
    /// App icons by lowercase exe path; `None` when the exe has no icon.
    icons: HashMap<String, Option<slint::Image>>,
    /// What the open confirmation would end: a name and the processes, in order.
    pending: Option<(String, Vec<ProcessKey>)>,
    /// A message for the status bar, with the time it was set.
    message: Option<(String, Instant)>,
}

/// How many new app icons are read per update; the rest follow in the next seconds.
const ICONS_PER_UPDATE: usize = 24;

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
            disk: Trace::default(),
            net: Trace::default(),
            gpu: Trace::default(),
            sort: SortBy::Cpu,
            descending: true,
            filter: String::new(),
            expanded: HashSet::new(),
            selected: String::new(),
            rows: Rc::new(VecModel::default()),
            strips: Rc::new(VecModel::default()),
            groups: Vec::new(),
            layout: Vec::new(),
            details: Rc::new(VecModel::default()),
            icons: HashMap::new(),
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
        }
        let d = &snapshot.devices;
        self.disk.push(d.disk_active_percent);
        self.net
            .push(d.network_received_per_sec + d.network_sent_per_sec);
        self.gpu.push(d.gpu_percent);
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
        // Seismo's exe has no version information yet, so name its own row here.
        let me = std::process::id();
        if let Some(g) = groups
            .iter_mut()
            .find(|g| g.members.len() == 1 && g.members[0].key.pid == me)
        {
            g.title = "Seismo".to_string();
        }
        groups.retain(|g| matches_filter(g, &self.filter));
        sort_groups(&mut groups, self.sort, self.descending);
        let ctx = Context {
            own_pid: std::process::id(),
            windows_dir: self.collector.windows_dir(),
            total_memory: self.memory.total,
        };
        let models = view::rows(&groups, &self.expanded, &ctx);
        self.layout = view::layout(&models);
        // Icons are read from the exes a few at a time, so no single update takes long.
        let mut budget = ICONS_PER_UPDATE;
        let rows: Vec<Row> = models
            .into_iter()
            .map(|r| {
                let icon = r
                    .icon_path
                    .as_deref()
                    .and_then(|p| cached_icon(&mut self.icons, p, &mut budget));
                to_slint_row(r, icon)
            })
            .collect();
        self.rows.set_vec(rows);

        let (cpu_path, cpu_pen) = self.cpu.path(100.0);
        let (mem_path, mem_pen) = self.mem.path(100.0);
        let (disk_path, disk_pen) = self.disk.path(100.0);
        let (gpu_path, gpu_pen) = self.gpu.path(100.0);
        // The network has no fixed maximum: scale to the busiest second shown, at least
        // 1 Mb/s (125,000 bytes per second).
        let (net_path, net_pen) = self.net.path(self.net.max().max(125_000.0));
        let gb = |bytes: u64| format!("{:.1}", bytes as f64 / 1_073_741_824.0);
        let d = &current.devices;
        let (net_value, net_unit) = split_unit(&format::bits(self.net.last()));
        let gpu_detail = match (d.gpu_engine.as_str(), d.gpu_dedicated_bytes) {
            ("", 0) => "idle".to_string(),
            ("", bytes) => format!("{} GB dedicated", gb(bytes)),
            (engine, bytes) => format!("{engine} · {} GB dedicated", gb(bytes)),
        };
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
                "DISK",
                format!("{:.0}", self.disk.last()),
                "% active",
                format!(
                    "read {} · write {}",
                    format::rate(d.disk_read_per_sec),
                    format::rate(d.disk_write_per_sec)
                ),
                disk_path,
                disk_pen,
            ),
            strip(
                "NETWORK",
                net_value,
                &net_unit,
                format!(
                    "↓ {} · ↑ {}",
                    format::bits(d.network_received_per_sec),
                    format::bits(d.network_sent_per_sec)
                ),
                net_path,
                net_pen,
            ),
            strip(
                "GPU",
                format!("{:.0}", self.gpu.last()),
                "%",
                gpu_detail,
                gpu_path,
                gpu_pen,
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
        ui.set_cpu_total(format!("{:.0}%", self.cpu.last()).into());
        ui.set_mem_total(format!("{:.0}%", self.mem.last()).into());
        ui.set_disk_total(format!("{:.0}%", self.disk.last()).into());
        ui.set_gpu_total(format!("{:.0}%", self.gpu.last()).into());
        let left = match &self.message {
            Some((text, at)) if at.elapsed() < MESSAGE_FOR => text.clone(),
            _ => "Disk per app: reads and writes per second. The disk total is the time the disk was busy.".to_string(),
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
        if let Some(slot) = self.layout.iter().find(|s| s.id == id) {
            ui.invoke_ensure_row_visible(slot.top, slot.bottom);
        }
        ui.set_selected_id(id.as_str().into());
        self.selected = id;
        if ui.get_details_visible() {
            self.show_details(ui);
        }
    }

    /// The process the selection stands for: the process itself, or an app's busiest one.
    fn selected_member(&self) -> Option<(&AppGroup, &Member)> {
        if let Some(rest) = self.selected.strip_prefix("pid:") {
            let (pid, created) = rest.split_once(':')?;
            let key = ProcessKey {
                pid: pid.parse().ok()?,
                create_time: created.parse().ok()?,
            };
            return self
                .groups
                .iter()
                .find_map(|g| g.members.iter().find(|m| m.key == key).map(|m| (g, m)));
        }
        let g = self.groups.iter().find(|g| g.id == self.selected)?;
        Some((g, g.members.first()?))
    }

    /// Fills the details pane for the selection.
    fn show_details(&mut self, ui: &MainWindow) {
        let Some((g, m)) = self.selected_member() else {
            ui.set_details_visible(false);
            return;
        };
        let parent = self
            .current
            .as_ref()
            .and_then(|s| s.processes.iter().find(|p| p.pid == m.parent_pid))
            .map_or_else(
                || format!("PID {} (no longer running)", m.parent_pid),
                |p| format!("{} · PID {}", p.name, p.pid),
            );
        let field = |label: &str, value: String| Field {
            label: label.into(),
            value: value.into(),
        };
        let unknown = || "not available without administrator rights".to_string();
        let is_app = !self.selected.starts_with("pid:");
        let mut fields = Vec::new();
        if is_app && g.members.len() > 1 {
            fields.push(field(
                "App",
                format!(
                    "{} · {} processes · {} in total",
                    g.title,
                    g.members.len(),
                    format::memory(g.memory)
                ),
            ));
            fields.push(field(
                "Shown process",
                "the busiest one; expand the row to pick another".into(),
            ));
        }
        fields.extend([
            field("Image", m.name.clone()),
            field("Process ID", m.key.pid.to_string()),
            field("Parent", parent),
            field("Path", m.path.clone().unwrap_or_else(unknown)),
            field(
                "Command line",
                command_line(m.key.pid).unwrap_or_else(unknown),
            ),
            field(
                "Started",
                local_datetime(m.key.create_time).unwrap_or_else(unknown),
            ),
            field(
                "Priority",
                priority_label(m.key.pid).map_or_else(unknown, str::to_string),
            ),
            field("Memory", format::memory(m.memory)),
            field("Threads", m.threads.to_string()),
            field("Handles", m.handles.to_string()),
            field(
                "Session",
                if m.session_id == 0 {
                    "0 (services and system)".into()
                } else {
                    m.session_id.to_string()
                },
            ),
        ]);
        self.details.set_vec(fields);
        ui.set_details_title(
            if is_app {
                g.title.clone()
            } else {
                format!("{} · PID {}", m.name, m.key.pid)
            }
            .into(),
        );
        ui.set_details_visible(true);
    }

    /// Carries out a right-click menu command (or Enter for details) on a row.
    fn menu(&mut self, ui: &MainWindow, id: &str, action: &str) {
        self.selected = id.to_string();
        ui.set_selected_id(id.into());
        match action {
            "end" => self.request_end(ui, false),
            "tree" => self.request_end(ui, true),
            "details" => self.show_details(ui),
            "hide-details" => ui.set_details_visible(false),
            "toggle" => {
                if !self.expanded.remove(id) {
                    self.expanded.insert(id.to_string());
                }
                self.render(ui);
            }
            "open" => {
                let path = self.selected_member().and_then(|(g, m)| {
                    m.path
                        .clone()
                        .or_else(|| g.members.iter().find_map(|x| x.path.clone()))
                });
                let note = match path {
                    Some(path) => match open_file_location(&path) {
                        Ok(()) => format!("Opened the folder of {path}."),
                        Err(e) => format!("Could not open the folder: {e}."),
                    },
                    None => "The file path of this process is not available without administrator rights.".into(),
                };
                self.note(ui, note);
            }
            copy if copy.starts_with("copy:") => {
                let Some((g, m)) = self.selected_member() else {
                    return;
                };
                let (what, text) = match &copy[5..] {
                    "name" => (
                        "name",
                        if id.starts_with("pid:") {
                            m.name.clone()
                        } else {
                            g.title.clone()
                        },
                    ),
                    "pid" => ("process ID", m.key.pid.to_string()),
                    "path" => ("file path", m.path.clone().unwrap_or_default()),
                    _ => ("command line", command_line(m.key.pid).unwrap_or_default()),
                };
                let note = if text.is_empty() {
                    format!("The {what} is not available without administrator rights.")
                } else {
                    match copy_text(&text) {
                        Ok(()) => format!("Copied the {what}."),
                        Err(_) => "Could not copy: another app is using the clipboard.".into(),
                    }
                };
                self.note(ui, note);
            }
            set if set.starts_with("priority:") => {
                let priority = match &set[9..] {
                    "high" => Priority::High,
                    "above-normal" => Priority::AboveNormal,
                    "below-normal" => Priority::BelowNormal,
                    "low" => Priority::Low,
                    _ => Priority::Normal,
                };
                let Some((name, keys)) = self.selected_targets(false) else {
                    return;
                };
                let (mut done, mut admin) = (0, 0);
                for key in keys {
                    match set_priority(key, priority) {
                        Ok(()) => done += 1,
                        Err(EndError::NeedsAdmin) => admin += 1,
                        Err(_) => {}
                    }
                }
                let mut note = format!(
                    "Set {} to {} priority for {done} of its processes.",
                    name,
                    priority.label().to_lowercase()
                );
                if admin > 0 {
                    note.push_str(&format!(" {admin} need administrator rights."));
                }
                self.note(ui, note);
                if ui.get_details_visible() {
                    self.show_details(ui);
                }
            }
            _ => {}
        }
    }

    /// Shows a short message in the status bar.
    fn note(&mut self, ui: &MainWindow, text: String) {
        ui.set_status_left(text.as_str().into());
        self.message = Some((text, Instant::now()));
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
        // Picks the strip's colour: CPU blue, memory violet, disk green, network orange, GPU teal.
        metric: match label {
            "CPU" => 0,
            "MEMORY" => 1,
            "DISK" => 2,
            "NETWORK" => 3,
            _ => 4,
        },
    }
}

/// "18.2 MB/s" -> ("18.2", "MB/s").
fn split_unit(text: &str) -> (String, String) {
    match text.split_once(' ') {
        Some((v, u)) => (v.to_string(), u.to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// The icon for an exe, read once and cached by lowercase path. Reading counts against
/// `budget`; when it is used up, the row shows the default glyph until a later update.
fn cached_icon(
    icons: &mut HashMap<String, Option<slint::Image>>,
    path: &str,
    budget: &mut usize,
) -> Option<slint::Image> {
    let key = path.to_lowercase();
    if let Some(cached) = icons.get(&key) {
        return cached.clone();
    }
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let image = exe_icon(path).map(|px| {
        let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            &px.rgba, px.width, px.height,
        );
        slint::Image::from_rgba8(buffer)
    });
    icons.insert(key, image.clone());
    image
}

fn to_slint_row(r: RowModel, icon: Option<slint::Image>) -> Row {
    Row {
        has_icon: icon.is_some(),
        icon: icon.unwrap_or_default(),
        service: r.service,
        id: r.id.into(),
        title: r.title.into(),
        subtitle: r.subtitle.into(),
        cpu: r.cpu.into(),
        cpu_heat: r.cpu_heat,
        mem_heat: r.mem_heat,
        disk: r.disk.into(),
        disk_heat: r.disk_heat,
        gpu: r.gpu.into(),
        gpu_heat: r.gpu_heat,
        header: r.header,
        has_path: r.has_path,
        memory: r.memory.into(),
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
        // The table has no process-count column; the count is part of the name.
        SortBy::Name | SortBy::Processes => Column::Name,
        SortBy::Cpu => Column::Cpu,
        SortBy::Memory => Column::Memory,
        SortBy::Io => Column::Disk,
        SortBy::Gpu => Column::Gpu,
    }
}

fn sort_of(column: Column) -> SortBy {
    match column {
        Column::Name => SortBy::Name,
        Column::Cpu => SortBy::Cpu,
        Column::Memory => SortBy::Memory,
        Column::Disk => SortBy::Io,
        Column::Gpu => SortBy::Gpu,
    }
}

/// Shows the chosen look. "System" asks Windows whether apps should be dark.
fn apply_theme(ui: &MainWindow, choice: ThemeChoice) {
    let dark = match choice {
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
        ThemeChoice::System => seismo_collect::system::apps_use_dark_theme().unwrap_or(false),
    };
    ui.global::<Theme>().set_dark(dark);
    ui.set_theme_choice(
        match choice {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
        .into(),
    );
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
    // Saved settings. SEISMO_THEME=light or dark overrides the saved theme for this run.
    let saved = Settings::load();
    ui.set_show_graphs(saved.show_graphs);
    let theme = match std::env::var("SEISMO_THEME").as_deref() {
        Ok("light") => ThemeChoice::Light,
        Ok("dark") => ThemeChoice::Dark,
        _ => saved.theme,
    };
    apply_theme(&ui, theme);

    let weak = ui.as_weak();
    ui.on_settings_changed(move || {
        let Some(ui) = weak.upgrade() else { return };
        let theme = match ui.get_theme_choice().as_str() {
            "light" => ThemeChoice::Light,
            "dark" => ThemeChoice::Dark,
            _ => ThemeChoice::System,
        };
        apply_theme(&ui, theme);
        Settings {
            show_graphs: ui.get_show_graphs(),
            theme,
        }
        .save();
    });

    let state = Rc::new(RefCell::new(State::new()));
    {
        let s = state.borrow();
        ui.set_rows(ModelRc::from(s.rows.clone()));
        ui.set_strips(ModelRc::from(s.strips.clone()));
        ui.set_details(ModelRc::from(s.details.clone()));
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

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_menu(move |id, action| {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().menu(&ui, &id, &action);
        }
    });

    ui.run()
}
