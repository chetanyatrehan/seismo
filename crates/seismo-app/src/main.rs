//! Seismo, a fast task manager for Windows.
//!
//! This file connects the Slint UI (`ui/*.slint`) to the collector: it samples once per
//! second, records the history for Rewind (`recording.rs`), turns the samples into rows and
//! traces (`view.rs`, `rewind_page.rs`), and handles the UI's callbacks. When the window is
//! closed, Seismo keeps recording with an icon in the notification area (`tray` in the
//! collector) and stops drawing.

// Release builds are GUI apps, so Windows does not open a console window next to them.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_icon;
mod end_task;
mod recording;
mod rewind;
mod rewind_page;
mod settings;
mod startup_page;
mod startup_view;
mod view;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use seismo_collect::Collector;
use seismo_collect::actions::{EndError, end_process};
use seismo_collect::autostart;
use seismo_collect::details::{command_line, exe_path};
use seismo_collect::icons::exe_icon;
use seismo_collect::instance;
use seismo_collect::priority::{Priority, priority_label, set_priority};
use seismo_collect::shell::{copy_text, open_file_location};
use seismo_collect::system::{MemoryStatus, local_clock, local_datetime, memory_status};
use seismo_collect::tray::{Tray, TrayEvent, small_icon_size};
use seismo_core::end::{PlanContext, plan, with_descendants};
use seismo_core::format;
use seismo_core::group::{AppGroup, Member, SortBy, group_processes, matches_filter, sort_groups};
use seismo_core::process::{ProcessKey, Snapshot};
use seismo_core::rate::{process_rates, system_cpu_percent};
use seismo_history::Totals;
use slint::{
    CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel,
};

use recording::Recorder;
use rewind_page::RewindView;
use settings::{RETENTION_CHOICES, Settings, ThemeChoice};
use startup_page::StartupPage;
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
use ui::{Column, Field, MainWindow, Page, Row, StripData, Theme};

/// The name of the mutex that keeps Seismo to one copy per sign-in session.
const INSTANCE_NAME: &str = "Seismo.SingleInstance";

/// Everything Seismo remembers between samples.
struct State {
    collector: Collector,
    previous: Option<Snapshot>,
    current: Option<Snapshot>,
    memory: MemoryStatus,
    cpu: Trace,
    mem: Trace,
    gpu: Trace,
    /// Every app, grouped from the latest two samples, before filtering.
    all_groups: Vec<AppGroup>,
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
    settings: Settings,
    recorder: Recorder,
    rewind: RewindView,
    startup: StartupPage,
    /// The notification area icon, while Seismo has one.
    tray: Option<Tray>,
    /// Started by Windows at sign-in (`--background`), without a window.
    background: bool,
}

/// How many new app icons are read per update; the rest follow in the next seconds.
const ICONS_PER_UPDATE: usize = 24;

/// How long a result message stays in the status bar.
const MESSAGE_FOR: Duration = Duration::from_secs(8);

impl State {
    fn new(settings: Settings, background: bool) -> Self {
        Self {
            collector: Collector::new(),
            previous: None,
            current: None,
            memory: MemoryStatus::default(),
            cpu: Trace::default(),
            mem: Trace::default(),
            gpu: Trace::default(),
            all_groups: Vec::new(),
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
            settings,
            recorder: Recorder::default(),
            rewind: RewindView::new(),
            startup: StartupPage::new(),
            tray: None,
            background,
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
        self.gpu.push(snapshot.devices.gpu_percent);
        if self.memory.total > 0 {
            self.mem
                .push(self.memory.used() as f64 / self.memory.total as f64 * 100.0);
        }
        self.previous = self.current.replace(snapshot);
    }

    /// Groups the latest two samples into apps, with the names known so far.
    fn regroup(&mut self) {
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
        self.all_groups = groups;
    }

    /// Records the latest sample for Rewind.
    fn record(&mut self) {
        // The first sample has no rates yet, so its CPU use would read 0.
        if self.previous.is_none() || !self.settings.record_history {
            return;
        }
        let totals = Totals {
            cpu: self.cpu.last() as f32,
            memory_used: self.memory.used(),
            memory_total: self.memory.total,
            gpu: self.gpu.last() as f32,
        };
        self.recorder.record(&self.all_groups, totals);
    }

    /// One second: sample, label, record, and update what is on screen.
    fn tick(&mut self, ui: &MainWindow) {
        self.sample();
        if let Some(snapshot) = self.current.clone() {
            self.collector.refresh_labels(&snapshot);
        }
        self.regroup();
        self.record();
        // If the icon could not be added (the taskbar was not ready at sign-in), try again.
        self.update_tray();
        self.update_ui(ui);
    }

    /// Fills the page that is shown. Nothing is drawn while the window is hidden.
    fn update_ui(&mut self, ui: &MainWindow) {
        if !ui.window().is_visible() {
            return;
        }
        match ui.get_page() {
            Page::Live => self.render(ui),
            Page::Rewind => {
                self.render_status(ui);
                self.render_rewind(ui);
            }
            Page::Settings => {
                self.render_status(ui);
                ui.set_history_note(self.recorder.note(self.settings.record_history).into());
            }
            Page::Startup => {
                self.render_status(ui);
                // Filled only when something changed, so buttons are not rebuilt every
                // second under the mouse.
                if self.startup.dirty() {
                    self.render_startup(ui);
                }
            }
            _ => self.render_status(ui),
        }
    }

    /// Rebuilds the live view's rows and strips and pushes them to the UI.
    fn render(&mut self, ui: &MainWindow) {
        let Some(current) = &self.current else { return };
        let mut groups: Vec<AppGroup> = self
            .all_groups
            .iter()
            .filter(|g| matches_filter(g, &self.filter))
            .cloned()
            .collect();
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
        let (gpu_path, gpu_pen) = self.gpu.path(100.0);
        let gb = |bytes: u64| format!("{:.1}", bytes as f64 / 1_073_741_824.0);
        let d = &current.devices;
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
                "GPU",
                format!("{:.0}", self.gpu.last()),
                "%",
                gpu_detail,
                gpu_path,
                gpu_pen,
            ),
        ]);

        ui.set_clock(local_clock().into());
        ui.set_cpu_total(format!("{:.0}%", self.cpu.last()).into());
        ui.set_mem_total(format!("{:.0}%", self.mem.last()).into());
        ui.set_gpu_total(format!("{:.0}%", self.gpu.last()).into());
        let left = self.message_or(
            "Right-click an app for more actions. Press / to filter, Delete to end the selected app.",
        );
        ui.set_status_left(left.into());
        ui.set_status_right(
            format!(
                "{} processes · {} apps shown · {}",
                current.processes.len(),
                groups.len(),
                self.own_use()
            )
            .into(),
        );
        ui.set_selected_id(self.selected.as_str().into());
        ui.set_sort_column(column_of(self.sort));
        ui.set_sort_descending(self.descending);
        self.groups = groups;
    }

    /// The status bar on pages other than the live view.
    fn render_status(&mut self, ui: &MainWindow) {
        let hint = if ui.get_page() == Page::Rewind {
            match (
                self.settings.record_history,
                self.recorder.problem(),
                self.recorder.store(),
            ) {
                (false, _, _) => "Recording is off. Turn it on in Settings.".to_string(),
                (_, Some(problem), _) => format!("History is not being recorded: {problem}."),
                (_, None, Some(store)) => format!(
                    "Recording: the last hour every second, older history every minute · {} on disk",
                    format::size(store.disk_bytes())
                ),
                (_, None, None) => "Opening the history…".to_string(),
            }
        } else if ui.get_page() == Page::Startup {
            "Turning an entry off or delaying it can be undone here at any time.".to_string()
        } else {
            "Press 1 for the live view.".to_string()
        };
        let left = self.message_or(&hint);
        ui.set_status_left(left.into());
        let processes = self.current.as_ref().map_or(0, |c| c.processes.len());
        ui.set_status_right(format!("{processes} processes · {}", self.own_use()).into());
    }

    /// The latest result message, or `fallback` once it is old.
    fn message_or(&self, fallback: &str) -> String {
        match &self.message {
            Some((text, at)) if at.elapsed() < MESSAGE_FOR => text.clone(),
            _ => fallback.to_string(),
        }
    }

    /// "Seismo 14 MB · 0.1%": what Seismo itself uses.
    fn own_use(&self) -> String {
        let me = std::process::id();
        let mine = self
            .all_groups
            .iter()
            .flat_map(|g| &g.members)
            .find(|m| m.key.pid == me);
        format!(
            "Seismo {} · {}",
            format::memory(mine.map_or(0, |m| m.memory)),
            format::percent(mine.map_or(0.0, |m| m.cpu_percent))
        )
    }

    fn render_startup(&mut self, ui: &MainWindow) {
        let icons = &mut self.icons;
        let mut budget = ICONS_PER_UPDATE;
        let mut lookup = |path: &str| cached_icon(icons, path, &mut budget);
        self.startup.render(ui, &mut lookup);
    }

    /// Takes the Startup worker's answers and shows them.
    fn poll_startup(&mut self, ui: &MainWindow) {
        if let Some(note) = self.startup.poll() {
            if let Some(note) = note {
                self.note(ui, note);
            }
            if ui.get_page() == Page::Startup && ui.window().is_visible() {
                self.render_startup(ui);
            }
        }
    }

    fn render_rewind(&mut self, ui: &MainWindow) {
        let icons = &mut self.icons;
        let mut budget = ICONS_PER_UPDATE;
        let mut lookup = |path: &str| cached_icon(icons, path, &mut budget);
        self.rewind.render(
            ui,
            self.recorder.store(),
            self.settings.record_history,
            self.settings.retention_hours,
            &mut lookup,
        );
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
        ui.set_dialog_kind("end".into());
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
        self.regroup();
        self.render(ui);
    }

    fn cancel_end(&mut self, ui: &MainWindow) {
        self.pending = None;
        ui.set_dialog_visible(false);
    }

    /// Asks before deleting the history.
    fn request_clear_history(&mut self, ui: &MainWindow) {
        let size = self
            .recorder
            .store()
            .map(|s| format!(" ({})", format::size(s.disk_bytes())))
            .unwrap_or_default();
        ui.set_dialog_kind("clear".into());
        ui.set_dialog_title("Delete the history?".into());
        ui.set_dialog_body(
            format!(
                "Everything Rewind has recorded{size} and its events will be deleted. Recording goes on from now."
            )
            .into(),
        );
        ui.set_dialog_details("".into());
        ui.set_dialog_caution("This cannot be undone.".into());
        ui.set_dialog_confirm_text("Delete history".into());
        ui.set_dialog_can_confirm(true);
        ui.set_dialog_visible(true);
    }

    fn clear_history(&mut self, ui: &MainWindow) {
        ui.set_dialog_visible(false);
        let note = match self.recorder.clear() {
            Ok(()) => "Deleted the history.".to_string(),
            Err(e) => format!("Could not delete all of the history: {e}."),
        };
        self.rewind.go_live();
        self.note(ui, note);
        ui.set_history_note(self.recorder.note(self.settings.record_history).into());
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

    /// Whether Seismo should keep running when its window is closed.
    fn keeps_running(&self) -> bool {
        self.settings.keep_in_tray || self.background
    }

    /// Whether its icon is in the notification area, so the window can be hidden.
    fn has_tray_icon(&self) -> bool {
        self.tray.as_ref().is_some_and(Tray::is_shown)
    }

    /// Shows the icon when Seismo should have one, and removes it otherwise.
    fn update_tray(&mut self) {
        let want = self.keeps_running();
        if let Some(tray) = &mut self.tray {
            if want {
                let _ = tray.show();
            } else {
                tray.hide();
            }
        }
    }

    /// Stops recording and removes the icon, before quitting.
    fn shut_down(&mut self) {
        self.recorder.stop();
        self.tray = None;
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
        // Picks the strip's colour: CPU blue, memory violet, GPU teal.
        metric: match label {
            "CPU" => 0,
            "MEMORY" => 1,
            _ => 2,
        },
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
        SortBy::Name => Column::Name,
        SortBy::Cpu => Column::Cpu,
        SortBy::Memory => Column::Memory,
        SortBy::Gpu => Column::Gpu,
    }
}

fn sort_of(column: Column) -> SortBy {
    match column {
        Column::Name => SortBy::Name,
        Column::Cpu => SortBy::Cpu,
        Column::Memory => SortBy::Memory,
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

/// Shows the window (it may be hidden in the notification area) and brings it forward.
fn show_window(ui: &MainWindow, state: &Rc<RefCell<State>>) {
    let _ = ui.show();
    ui.window().set_minimized(false);
    instance::bring_to_front("Seismo");
    state.borrow_mut().update_ui(ui);
}

/// Keeps the "Start with Windows" entry pointing at this exe if the exe it named is gone
/// (Seismo was moved or reinstalled elsewhere).
fn repair_autostart() {
    let Some(command) = autostart::current() else {
        return;
    };
    let named = command.split('"').nth(1).map(std::path::PathBuf::from);
    if named.as_ref().is_some_and(|p| p.exists()) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = autostart::enable(&exe);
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
    let background = std::env::args().any(|a| a == autostart::BACKGROUND_ARG);
    // One Seismo per session: a second start shows the running one and ends.
    let Some(_instance) = instance::claim(INSTANCE_NAME) else {
        if !background {
            // The running Seismo may still be creating its window; try for 2 seconds.
            for _ in 0..20 {
                if instance::wake_running() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        return Ok(());
    };

    let ui = MainWindow::new()?;
    startup_mark("window created");
    ui.set_app_icon(app_icon::image(64));
    // Saved settings. SEISMO_THEME=light or dark overrides the saved theme for this run.
    let saved = Settings::load();
    ui.set_show_graphs(saved.show_graphs);
    ui.set_record_history(saved.record_history);
    ui.set_retention_index(
        RETENTION_CHOICES
            .iter()
            .position(|h| *h == saved.retention_hours)
            .unwrap_or(0) as i32,
    );
    ui.set_keep_in_tray(saved.keep_in_tray);
    ui.set_start_with_windows(autostart::current().is_some());
    let theme = match std::env::var("SEISMO_THEME").as_deref() {
        Ok("light") => ThemeChoice::Light,
        Ok("dark") => ThemeChoice::Dark,
        _ => saved.theme,
    };
    apply_theme(&ui, theme);
    // SEISMO_PAGE opens another page first, for screenshots and measurements.
    match std::env::var("SEISMO_PAGE").as_deref() {
        Ok("rewind") => ui.set_page(Page::Rewind),
        Ok("settings") => ui.set_page(Page::Settings),
        Ok("startup") => {
            ui.set_page(Page::Startup);
            ui.invoke_page_changed();
        }
        _ => {}
    }

    let state = Rc::new(RefCell::new(State::new(saved, background)));
    {
        let s = state.borrow();
        ui.set_rows(ModelRc::from(s.rows.clone()));
        ui.set_strips(ModelRc::from(s.strips.clone()));
        ui.set_details(ModelRc::from(s.details.clone()));
        s.rewind.bind(&ui);
        s.startup.bind(&ui);
    }
    // The first frame shows real rows: one sample now, rates from the next one.
    {
        let mut s = state.borrow_mut();
        s.sample();
        s.regroup();
        startup_mark("first sample taken");
        s.render(&ui);
        startup_mark("first rows set");
    }
    Timer::single_shot(Duration::ZERO, || startup_mark("event loop running"));

    // After the first frame: friendly app names (about 30 ms), the history (it reads the
    // recorded files once), the tray icon and the start-up entry check.
    let weak = ui.as_weak();
    let st = state.clone();
    Timer::single_shot(Duration::from_millis(300), move || {
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut s = st.borrow_mut();
            if let Some(snapshot) = s.current.clone() {
                s.collector.refresh_labels(&snapshot);
            }
            s.regroup();
            if s.settings.record_history {
                let hours = s.settings.retention_hours;
                s.recorder.start(hours);
            }
            startup_mark("history opened");
        }
        let icon_size = small_icon_size();
        let weak = ui.as_weak();
        let st2 = st.clone();
        let tray = Tray::new(
            &app_icon::draw(icon_size),
            icon_size,
            "Seismo: recording CPU, memory and GPU",
            move |event| {
                // The icon's messages arrive inside Windows' message handling, perhaps
                // with a menu open: act on them a moment later, from the event loop.
                let weak = weak.clone();
                let st = st2.clone();
                if event == TrayEvent::EndSession {
                    // Windows ends the process right after this returns: write the events
                    // that are still going on now. The state is free unless Windows signs
                    // out in the middle of other work, which the history survives anyway.
                    if let Ok(mut s) = st2.try_borrow_mut() {
                        s.recorder.stop();
                    }
                    return;
                }
                Timer::single_shot(Duration::ZERO, move || {
                    let Some(ui) = weak.upgrade() else { return };
                    match event {
                        TrayEvent::Open => show_window(&ui, &st),
                        TrayEvent::Quit => {
                            st.borrow_mut().shut_down();
                            let _ = slint::quit_event_loop();
                        }
                        TrayEvent::EndSession => {}
                    }
                });
            },
        );
        let unreachable = {
            let mut s = st.borrow_mut();
            s.tray = tray.ok();
            s.update_tray();
            s.update_ui(&ui);
            // Started in the background but there is no icon window to open it from.
            s.background && s.tray.is_none()
        };
        if unreachable {
            let _ = ui.show();
        }
        repair_autostart();
    });

    let weak = ui.as_weak();
    let st = state.clone();
    let ticker = Timer::default();
    ticker.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().tick(&ui);
        }
    });

    // Closing the window keeps Seismo recording in the notification area. Without an icon
    // there (it could not be added), the window is minimized instead, so Seismo stays
    // reachable; with "keep recording" off, Seismo quits.
    let weak = ui.as_weak();
    let st = state.clone();
    ui.window().on_close_requested(move || {
        let mut s = st.borrow_mut();
        if s.keeps_running() && !s.has_tray_icon() {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_minimized(true);
            }
            return CloseRequestResponse::KeepWindowShown;
        }
        if s.keeps_running() {
            if !s.settings.tray_note_shown {
                if let Some(tray) = &s.tray {
                    tray.notify(
                        "Seismo is still recording",
                        "It keeps the history for Rewind from here. Right-click the icon to quit.",
                    );
                }
                s.settings.tray_note_shown = true;
                s.settings.save();
            }
            if let Some(ui) = weak.upgrade() {
                ui.set_dialog_visible(false);
                s.pending = None;
            }
            return CloseRequestResponse::HideWindow;
        }
        s.shut_down();
        let _ = slint::quit_event_loop();
        CloseRequestResponse::HideWindow
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_settings_changed(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = st.borrow_mut();
        let theme = match ui.get_theme_choice().as_str() {
            "light" => ThemeChoice::Light,
            "dark" => ThemeChoice::Dark,
            _ => ThemeChoice::System,
        };
        apply_theme(&ui, theme);
        let hours = RETENTION_CHOICES
            .get(ui.get_retention_index().max(0) as usize)
            .copied()
            .unwrap_or(24);
        let record = ui.get_record_history();
        if record && !s.settings.record_history {
            s.recorder.start(hours);
        } else if !record && s.settings.record_history {
            s.recorder.stop();
        }
        if hours != s.settings.retention_hours {
            s.recorder.set_retention(hours);
        }
        s.settings.show_graphs = ui.get_show_graphs();
        s.settings.theme = theme;
        s.settings.record_history = record;
        s.settings.retention_hours = hours;
        s.settings.keep_in_tray = ui.get_keep_in_tray();
        s.settings.save();
        s.update_tray();
        ui.set_history_note(s.recorder.note(record).into());
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_start_with_windows_toggled(move |on| {
        let Some(ui) = weak.upgrade() else { return };
        let result = if on {
            std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| autostart::enable(&exe).map_err(|e| e.message()))
        } else {
            autostart::disable().map_err(|e| e.message())
        };
        ui.set_start_with_windows(autostart::current().is_some());
        let note = match (result, on) {
            (Ok(()), true) => {
                "Seismo will start in the notification area when you sign in.".to_string()
            }
            (Ok(()), false) => "Seismo will no longer start with Windows.".to_string(),
            (Err(e), _) => format!("Could not change the startup entry: {e}."),
        };
        st.borrow_mut().note(&ui, note);
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_clear_history_requested(move || {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().request_clear_history(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_clear_history_confirmed(move || {
        if let Some(ui) = weak.upgrade() {
            st.borrow_mut().clear_history(&ui);
        }
    });

    // The Startup worker's answers arrive on a channel; look for them every 100 ms while
    // some are expected.
    let weak = ui.as_weak();
    let st = state.clone();
    let startup_poll = Timer::default();
    startup_poll.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = st.borrow_mut();
        if s.startup.busy() {
            s.poll_startup(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_startup_step(move |direction| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.startup.step(direction);
            s.render_startup(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_startup_act(move |id, action| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.startup.act(&id, &action);
            s.render_startup(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_page_changed(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            if ui.get_page() == Page::Startup {
                s.startup.opened();
            }
            s.update_ui(&ui);
        }
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_startup_refresh(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.startup.refresh();
            s.render_startup(&ui);
        }
    });

    // Rewind.
    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_rewind_scrub(move |x| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.rewind.scrub(x);
            s.render_rewind(&ui);
        }
    });
    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_rewind_step(move |direction, big| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.rewind.step(direction, big);
            s.render_rewind(&ui);
        }
    });
    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_rewind_jump_event(move |direction| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.rewind.jump(direction);
            s.render_rewind(&ui);
        }
    });
    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_rewind_pick_event(move |i| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.rewind.pick(i.max(0) as usize);
            s.render_rewind(&ui);
        }
    });
    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_rewind_go_live(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.rewind.go_live();
            s.render_rewind(&ui);
        }
    });
    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_rewind_choose_span(move |i| {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.rewind.choose_span(i.max(0) as usize);
            s.render_rewind(&ui);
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

    // Started at sign-in: record without a window until the icon is clicked.
    if !background {
        ui.show()?;
    }
    slint::run_event_loop_until_quit()?;
    state.borrow_mut().shut_down();
    drop(ticker);
    drop(startup_poll);
    Ok(())
}
