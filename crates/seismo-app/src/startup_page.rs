//! The Startup page: a worker thread reads the event logs and startup entries and makes the
//! changes the user asks for, so the window never waits for them; the page shows the result.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use seismo_collect::startup::{Places, SwitchError, set_enabled};
use seismo_collect::{eventlog, startup as entries_of, tasks};
use seismo_core::boot::{self, Boot};
use seismo_core::startup::{self, DELAY_FOLDER, Entry, Source};
use slint::{ModelRc, VecModel};

use crate::startup_view::{self, DELAY_SECONDS, Status};
use crate::ui::{BarData, EntryData, FigureData, MainWindow, MarkData};

/// How many starts Seismo keeps in its own file.
const KEEP_BOOTS: usize = 100;

/// Where the starts read so far are kept: `%LOCALAPPDATA%\Seismo\boots.txt`.
/// `SEISMO_BOOTS_FILE` replaces it, for tests and measurements.
fn boots_file() -> Option<PathBuf> {
    if let Some(f) = std::env::var_os("SEISMO_BOOTS_FILE") {
        return Some(PathBuf::from(f));
    }
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Seismo").join("boots.txt"))
}

enum Job {
    Read,
    Switch(Entry, bool),
    Delay(Entry),
    UndoDelay(String, Option<Entry>),
}

/// What the worker found.
pub struct Found {
    boots: Vec<Boot>,
    entries: Vec<Entry>,
    delays: HashMap<String, (String, u32)>,
    /// A message about the last change, if one was made.
    note: Option<String>,
}

/// The worker: reads and changes startup data off the UI thread.
fn work(jobs: Receiver<Job>, done: Sender<Found>) {
    while let Ok(job) = jobs.recv() {
        let note = match job {
            Job::Read => None,
            Job::Switch(entry, on) => Some(switch(&Places::windows(), &entry, on)),
            Job::Delay(entry) => Some(delay(&Places::windows(), DELAY_FOLDER, &entry)),
            Job::UndoDelay(task, entry) => Some(undo_delay(
                &Places::windows(),
                DELAY_FOLDER,
                &task,
                entry.as_ref(),
            )),
        };
        let found = read(note);
        if done.send(found).is_err() {
            break;
        }
    }
}

fn read(note: Option<String>) -> Found {
    let file = boots_file();
    let saved = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| boot::from_text(&t))
        .unwrap_or_default();
    // Read the logs again from a day before the newest saved start, so its details fill in.
    let since = saved.last().map(|b| b.start - 86_400_000);
    let fresh = boot::assemble(&eventlog::boot_events(since));
    let boots = boot::merge(saved, fresh, KEEP_BOOTS);
    if let Some(f) = &file {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write a new file, then replace the old one, so a crash never leaves half a file.
        let tmp = f.with_extension("tmp");
        if std::fs::write(&tmp, boot::to_text(&boots)).is_ok() {
            let _ = std::fs::rename(&tmp, f);
        }
    }
    let mut entries = entries_of::entries(&Places::windows());
    entries.extend(tasks::logon_tasks().unwrap_or_default());
    let delays = tasks::delays(DELAY_FOLDER)
        .unwrap_or_default()
        .into_iter()
        .map(|d| (d.entry_id, (d.task_name, d.seconds)))
        .collect();
    Found {
        boots,
        entries,
        delays,
        note,
    }
}

fn switch(places: &Places, entry: &Entry, on: bool) -> String {
    let result = match entry.source {
        Source::Task => tasks::set_task_enabled(entry.id.trim_start_matches("task:"), on),
        _ => set_enabled(places, entry, on),
    };
    match result {
        Ok(()) if on => format!("{} will start with Windows again.", entry.name),
        Ok(()) => format!(
            "{} will no longer start with Windows. Turn it on again here at any time.",
            entry.name
        ),
        Err(SwitchError::NeedsAdmin) => {
            format!("Changing {} needs administrator rights.", entry.name)
        }
        Err(SwitchError::Failed(e)) => format!("Could not change {}: {e}", entry.name),
    }
}

/// Starts the entry a minute after sign-in: a task that runs its command, then the entry
/// turned off. If turning it off fails, the task is removed again, so it never starts twice.
fn delay(places: &Places, folder: &str, entry: &Entry) -> String {
    // Only the user's own Run key and Startup folder: the button offers nothing else, and
    // this keeps it that way if a request ever came from somewhere else.
    if !entry.source.can_delay() || !entry.switchable {
        return format!("{} cannot be delayed.", entry.name);
    }
    let Some(user) = tasks::current_user() else {
        return "Could not find out the current user's name.".into();
    };
    let (program, arguments) = startup::split_command(&startup::expand_env(&entry.command, |n| {
        std::env::var(n).ok()
    }));
    if program.is_empty() {
        return format!("Could not delay {}: its command is empty.", entry.name);
    }
    let working = std::path::Path::new(&program)
        .parent()
        .map(|p| p.display().to_string())
        .filter(|p| !p.is_empty());
    let task = startup::delay_task_name(&entry.name, &entry.id);
    let xml = startup::delay_task_xml(
        &user,
        &entry.id,
        &entry.name,
        &program,
        &arguments,
        working.as_deref(),
        DELAY_SECONDS,
    );
    if let Err(e) = tasks::add_task(folder, &task, &xml) {
        return format!("Could not delay {}: {}", entry.name, e.message());
    }
    match set_enabled(places, entry, false) {
        Ok(()) => format!(
            "{} will start {DELAY_SECONDS} seconds after you sign in. The task is in Task Scheduler, folder \\{folder}.",
            entry.name
        ),
        Err(e) => {
            let _ = tasks::remove_task(folder, &task);
            match e {
                SwitchError::NeedsAdmin => {
                    format!("Delaying {} needs administrator rights.", entry.name)
                }
                SwitchError::Failed(m) => format!("Could not delay {}: {m}", entry.name),
            }
        }
    }
}

/// Turns the entry back on, then removes the task. If the entry is gone, only the task goes.
fn undo_delay(places: &Places, folder: &str, task: &str, entry: Option<&Entry>) -> String {
    try_undo_delay(places, folder, task, entry).unwrap_or_else(|e| e)
}

/// `undo_delay`, telling success and failure apart: both carry the note to show.
fn try_undo_delay(
    places: &Places,
    folder: &str,
    task: &str,
    entry: Option<&Entry>,
) -> Result<String, String> {
    if let Some(entry) = entry
        && let Err(e) = set_enabled(places, entry, true)
    {
        let why = match e {
            SwitchError::NeedsAdmin => "it needs administrator rights".to_string(),
            SwitchError::Failed(m) => m,
        };
        return Err(format!(
            "Could not turn {} on again: {why}. The delay is kept.",
            entry.name
        ));
    }
    match tasks::remove_task(folder, task) {
        Ok(()) => Ok(match entry {
            Some(e) => format!("{} starts with Windows again, without a delay.", e.name),
            None => "Removed the delay task.".into(),
        }),
        Err(e) => Err(format!("Could not remove the delay task: {}", e.message())),
    }
}

/// Undoes every delay in `folder`, for the uninstaller: each delayed entry starts with
/// Windows again and its task goes. Returns how many were undone and how many failed.
pub fn undo_all_delays(places: &Places, folder: &str) -> (usize, usize) {
    let Ok(delays) = tasks::delays(folder) else {
        return (0, 1);
    };
    if delays.is_empty() {
        return (0, 0);
    }
    let mut entries = entries_of::entries(places);
    entries.extend(tasks::logon_tasks().unwrap_or_default());
    let mut result = (0, 0);
    for d in delays {
        let entry = entries.iter().find(|e| e.id == d.entry_id);
        match try_undo_delay(places, folder, &d.task_name, entry) {
            Ok(_) => result.0 += 1,
            Err(_) => result.1 += 1,
        }
    }
    result
}

/// The page's state on the UI thread.
pub struct StartupPage {
    jobs: Sender<Job>,
    done: Receiver<Found>,
    /// Requests sent and not answered yet.
    waiting: usize,
    boots: Vec<Boot>,
    entries: Vec<Entry>,
    delays: HashMap<String, (String, u32)>,
    /// Which start is shown: an index into `boots`.
    shown: Option<usize>,
    loaded: bool,
    /// When the data was last read, to read it again when the page opens later.
    read_at: Option<std::time::Instant>,
    /// Something changed since the page was last filled.
    dirty: bool,
    figures: Rc<VecModel<FigureData>>,
    bars: Rc<VecModel<BarData>>,
    marks: Rc<VecModel<MarkData>>,
    rows: Rc<VecModel<EntryData>>,
}

impl StartupPage {
    pub fn new() -> Self {
        let (jobs, job_rx) = channel();
        let (done_tx, done) = channel();
        // The worker ends when the page (and its sender) is dropped.
        let _ = std::thread::Builder::new()
            .name("startup".into())
            .spawn(move || work(job_rx, done_tx));
        Self {
            jobs,
            done,
            waiting: 0,
            boots: Vec::new(),
            entries: Vec::new(),
            delays: HashMap::new(),
            shown: None,
            loaded: false,
            read_at: None,
            dirty: true,
            figures: Rc::new(VecModel::default()),
            bars: Rc::new(VecModel::default()),
            marks: Rc::new(VecModel::default()),
            rows: Rc::new(VecModel::default()),
        }
    }

    pub fn bind(&self, ui: &MainWindow) {
        ui.set_startup_figures(ModelRc::from(self.figures.clone()));
        ui.set_startup_bars(ModelRc::from(self.bars.clone()));
        ui.set_startup_marks(ModelRc::from(self.marks.clone()));
        ui.set_startup_rows(ModelRc::from(self.rows.clone()));
    }

    fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_ok() {
            self.waiting += 1;
        }
    }

    /// Reads everything again, the first time the page opens and when asked.
    pub fn refresh(&mut self) {
        self.send(Job::Read);
    }

    /// Called when the page opens: reads the data if it never was, or is over two minutes
    /// old (startup apps may still have been starting, or Task Manager changed something).
    pub fn opened(&mut self) {
        self.dirty = true;
        let stale = self
            .read_at
            .is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(120));
        if stale && self.waiting == 0 {
            self.refresh();
        }
    }

    /// Whether the page needs filling again.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Whether answers are still expected; the app polls until there are none.
    pub fn busy(&self) -> bool {
        self.waiting > 0
    }

    /// Takes the worker's answers. Returns a message for the status bar, if a change was made.
    pub fn poll(&mut self) -> Option<Option<String>> {
        let mut got = None;
        loop {
            match self.done.try_recv() {
                Ok(found) => {
                    self.waiting = self.waiting.saturating_sub(1);
                    let follow_latest = self.shown.is_none_or(|i| i + 1 == self.boots.len());
                    self.boots = found.boots;
                    self.entries = found.entries;
                    self.delays = found.delays;
                    self.loaded = true;
                    self.read_at = Some(std::time::Instant::now());
                    self.dirty = true;
                    if follow_latest || self.shown.is_some_and(|i| i >= self.boots.len()) {
                        self.shown = self.boots.len().checked_sub(1);
                    }
                    got = Some(found.note.or(got.flatten()));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.waiting = 0;
                    break;
                }
            }
        }
        got
    }

    /// Shows an earlier (-1) or later (+1) start.
    pub fn step(&mut self, direction: i32) {
        self.dirty = true;
        if let Some(i) = self.shown {
            let next = i as i64 + i64::from(direction);
            if next >= 0 && (next as usize) < self.boots.len() {
                self.shown = Some(next as usize);
            }
        }
    }

    /// A button in the table: "switch" or "delay", for the row with this ID.
    pub fn act(&mut self, id: &str, action: &str) {
        self.dirty = true;
        let entry = self.entries.iter().find(|e| e.id == id).cloned();
        let delay = self.delays.get(id).cloned();
        match (action, entry, delay) {
            ("switch", Some(e), Some((task, _))) if e.enabled => {
                // On and delayed: it would start twice. Undoing the delay fixes that.
                self.send(Job::UndoDelay(task, Some(e)));
            }
            ("switch", Some(e), _) => {
                let on = !e.enabled;
                self.send(Job::Switch(e, on));
            }
            ("delay", e, Some((task, _))) => self.send(Job::UndoDelay(task, e)),
            ("delay", Some(e), None) => self.send(Job::Delay(e)),
            _ => {}
        }
    }

    /// Fills the page.
    pub fn render(&mut self, ui: &MainWindow, icons: &mut dyn FnMut(&str) -> Option<slint::Image>) {
        self.dirty = false;
        ui.set_startup_loading(!self.loaded);
        ui.set_startup_busy(self.busy());
        let Some(i) = self.shown else {
            ui.set_startup_title("".into());
            self.figures.set_vec(Vec::new());
            self.bars.set_vec(Vec::new());
            self.marks.set_vec(Vec::new());
            self.render_rows(ui, None, icons);
            return;
        };
        let b = &self.boots[i];
        let offset = crate::rewind_page::local_offset(b.start);
        let now = seismo_history::time::now();
        let when = crate::rewind::when(
            b.start + offset,
            now + crate::rewind_page::local_offset(now),
            false,
        );
        ui.set_startup_title(format!("{when} · {}", b.kind.label()).into());
        ui.set_startup_position(format!("start {} of {}", i + 1, self.boots.len()).into());
        ui.set_startup_has_earlier(i > 0);
        ui.set_startup_has_later(i + 1 < self.boots.len());
        self.figures.set_vec(
            startup_view::figures(&self.boots, i)
                .into_iter()
                .map(|f| FigureData {
                    label: f.label.into(),
                    value: f.value.into(),
                    detail: f.detail.into(),
                    warn: f.warn,
                })
                .collect::<Vec<_>>(),
        );
        let t = startup_view::timeline(b);
        self.bars.set_vec(
            t.bars
                .into_iter()
                .map(|bar| BarData {
                    label: bar.label.into(),
                    value: bar.value.into(),
                    x0: bar.x0,
                    x1: bar.x1,
                    kind: bar.kind,
                })
                .collect::<Vec<_>>(),
        );
        self.marks.set_vec(
            t.marks
                .into_iter()
                .map(|(x, label)| MarkData {
                    x,
                    label: label.into(),
                })
                .collect::<Vec<_>>(),
        );
        ui.set_startup_gap(t.gap_at.unwrap_or(-1.0));
        ui.set_startup_gap_label(t.gap_label.into());
        let boot = self.boots.get(i).cloned();
        self.render_rows(ui, boot.as_ref(), icons);
    }

    fn render_rows(
        &self,
        ui: &MainWindow,
        boot: Option<&Boot>,
        icons: &mut dyn FnMut(&str) -> Option<slint::Image>,
    ) {
        let delays: HashMap<String, u32> = self
            .delays
            .iter()
            .map(|(id, (_, s))| (id.clone(), *s))
            .collect();
        let rows = startup_view::rows(&self.entries, &delays, boot);
        let on = rows
            .iter()
            .filter(|r| !matches!(r.status, Status::Off))
            .count();
        ui.set_startup_summary(format!("{} entries · {on} start with Windows", rows.len()).into());
        let busy = self.busy();
        self.rows.set_vec(
            rows.into_iter()
                .map(|r| {
                    let icon = r.exe.as_deref().and_then(&mut *icons);
                    let (switch_text, delay_text) = match r.status {
                        Status::On => ("Turn off", "Delay 60 s"),
                        Status::Off => ("Turn on", "Delay 60 s"),
                        Status::Delayed(_) => ("Turn on", "Undo delay"),
                        Status::Twice(_) => ("Fix", "Undo delay"),
                    };
                    let delayed = matches!(r.status, Status::Delayed(_) | Status::Twice(_));
                    EntryData {
                        id: r.id.into(),
                        name: r.name.into(),
                        source: r.source.into(),
                        last: r
                            .last_ms
                            .map_or_else(|| "–".to_string(), startup_view::seconds)
                            .into(),
                        last_heat: r
                            .last_ms
                            .map_or(0.0, |ms| (ms as f32 / 10_000.0).clamp(0.0, 1.0)),
                        status: r.status.label().into(),
                        state: match r.status {
                            Status::On => 0,
                            Status::Off => 1,
                            Status::Delayed(_) => 2,
                            Status::Twice(_) => 3,
                        },
                        has_icon: icon.is_some(),
                        icon: icon.unwrap_or_default(),
                        switch_text: switch_text.into(),
                        // A delayed entry is turned on again with "Undo delay".
                        can_switch: r.can_switch
                            && !busy
                            && !matches!(r.status, Status::Delayed(_)),
                        delay_text: delay_text.into(),
                        can_delay: !busy && (r.can_delay || delayed),
                        locked: !r.can_switch && !delayed,
                    }
                })
                .collect::<Vec<_>>(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use seismo_collect::registry::{Key, delete_tree};
    use seismo_collect::startup::RegKey;
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;

    /// The whole delay and undo, end to end, on a placeholder only: a Run entry in a key of
    /// the test's own that runs `cmd.exe /c exit`, and a task folder of the test's own.
    #[test]
    fn delaying_a_placeholder_and_undoing_it() {
        let base = format!(r"Software\SeismoTest-delay-{}", std::process::id());
        let folder = format!("SeismoTest-delay-{}", std::process::id());
        // Cleans up even if an assert fails: the key and any task in the test's folder.
        struct Cleanup(String, String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                delete_tree(HKEY_CURRENT_USER, &self.0);
                for d in tasks::delays(&self.1).unwrap_or_default() {
                    let _ = tasks::remove_task(&self.1, &d.task_name);
                }
            }
        }
        let _cleanup = Cleanup(base.clone(), folder.clone());
        let k = |p: &str| RegKey {
            root: HKEY_CURRENT_USER,
            path: format!(r"{base}\{p}"),
        };
        let places = Places {
            run_user: k("Run"),
            run_machine: k("RunMachine"),
            run_machine32: k("RunMachine32"),
            approved_run_user: k(r"Approved\Run"),
            approved_run_machine: k(r"Approved\RunMachine"),
            approved_run32_machine: k(r"Approved\Run32"),
            approved_folder_user: k(r"Approved\StartupFolder"),
            approved_folder_machine: k(r"Approved\StartupFolderMachine"),
            folder_user: None,
            folder_machine: None,
            store_apps: k("SystemAppData"),
            store_packages: k("Packages"),
        };
        Key::create(HKEY_CURRENT_USER, &places.run_user.path)
            .unwrap()
            .set_text(
                "Seismo Test Placeholder",
                r#""C:\Windows\System32\cmd.exe" /c exit"#,
            )
            .unwrap();
        let entry = entries_of::entries(&places).remove(0);
        assert!(entry.enabled);

        let note = delay(&places, &folder, &entry);
        assert!(note.contains("60 seconds after you sign in"), "{note}");
        assert!(
            !entries_of::entries(&places)[0].enabled,
            "the entry is off while delayed"
        );
        let found = tasks::delays(&folder).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entry_id, entry.id);

        let note = undo_delay(&places, &folder, &found[0].task_name, Some(&entry));
        assert!(note.contains("again"), "{note}");
        assert!(
            entries_of::entries(&places)[0].enabled,
            "the entry is on again"
        );
        assert!(tasks::delays(&folder).unwrap().is_empty());

        // The uninstaller's undo of every delay.
        assert_eq!(undo_all_delays(&places, &folder), (0, 0), "nothing delayed");
        delay(&places, &folder, &entry);
        assert!(!entries_of::entries(&places)[0].enabled);
        assert_eq!(undo_all_delays(&places, &folder), (1, 0));
        assert!(entries_of::entries(&places)[0].enabled, "on again");
        assert!(tasks::delays(&folder).unwrap().is_empty(), "no task left");

        // Turning it off and on.
        assert!(switch(&places, &entry, false).contains("no longer"));
        assert!(!entries_of::entries(&places)[0].enabled);
        assert!(switch(&places, &entry, true).contains("again"));
    }
}
