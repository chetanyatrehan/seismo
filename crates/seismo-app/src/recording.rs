//! Records the history for Rewind: one sample per second with the busiest apps.

use std::path::PathBuf;

use seismo_core::format;
use seismo_core::group::AppGroup;
use seismo_history::{AppInfo, AppSample, OpenError, Options, Store, Tick, Totals, busiest};

/// The history folder: `%LOCALAPPDATA%\Seismo\History`. `SEISMO_HISTORY_DIR` replaces it,
/// for tests and measurements that must not touch the real history.
pub fn history_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("SEISMO_HISTORY_DIR") {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Seismo").join("History"))
}

pub fn options(retention_hours: u32) -> Options {
    Options {
        retention_hours,
        ..Options::default()
    }
}

/// The history store, while recording is on, and what went wrong if it could not be used.
#[derive(Default)]
pub struct Recorder {
    store: Option<Store>,
    problem: Option<String>,
}

impl Recorder {
    /// Opens the history, if it is not open yet. Reads every history file once (about 3 MB
    /// for 24 hours), so call it after the first frame.
    pub fn start(&mut self, retention_hours: u32) {
        if self.store.is_some() {
            return;
        }
        let Some(dir) = history_dir() else {
            self.problem = Some("there is no local app data folder".into());
            return;
        };
        match Store::open(&dir, options(retention_hours), seismo_history::time::now()) {
            Ok(store) => {
                self.store = Some(store);
                self.problem = None;
            }
            Err(OpenError::Locked) => {
                self.problem = Some("another Seismo is already recording it".into());
            }
            Err(e) => self.problem = Some(e.to_string()),
        }
    }

    /// Stops recording. Events still going on are written as ended now.
    pub fn stop(&mut self) {
        if let Some(mut store) = self.store.take() {
            let _ = store.close();
        }
        self.problem = None;
    }

    pub fn set_retention(&mut self, retention_hours: u32) {
        if let Some(store) = &mut self.store {
            store.set_options(options(retention_hours), seismo_history::time::now());
        }
    }

    pub fn store(&self) -> Option<&Store> {
        self.store.as_ref()
    }

    /// Records one sample: the totals, and the busiest of `groups`.
    pub fn record(&mut self, groups: &[AppGroup], totals: Totals) {
        let Some(store) = &mut self.store else { return };
        let picked = busiest(
            groups,
            |g| g.cpu_percent as f32,
            |g| g.memory,
            |g| g.gpu_percent as f32,
        );
        let tick = Tick {
            time: seismo_history::time::now(),
            totals,
            apps: picked.into_iter().map(|i| app_sample(&groups[i])).collect(),
        };
        match store.record(&tick) {
            Ok(()) => self.problem = None,
            // Disk full or similar: say so, and try again with the next sample.
            Err(e) => self.problem = Some(format!("could not write the history: {e}")),
        }
    }

    /// Deletes every history file.
    pub fn clear(&mut self) -> Result<(), String> {
        let Some(store) = &mut self.store else {
            // Not recording: delete the files without opening the history.
            let Some(dir) = history_dir() else {
                return Ok(());
            };
            let mut store = Store::open(&dir, Options::default(), seismo_history::time::now())
                .map_err(|e| e.to_string())?;
            return store.clear().map_err(|e| e.to_string());
        };
        store.clear().map_err(|e| e.to_string())
    }

    /// A line for the settings page about the history.
    pub fn note(&self, recording: bool) -> String {
        let place = r"%LOCALAPPDATA%\Seismo\History";
        if let Some(problem) = &self.problem {
            return format!("History is not being recorded: {problem}.");
        }
        match &self.store {
            Some(store) => format!(
                "The history takes {} in {place}.",
                format::size(store.disk_bytes())
            ),
            None if recording => format!("The history is kept in {place}."),
            None => format!("Recording is off. Any history recorded before is kept in {place}."),
        }
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// An app row as the history keeps it.
pub fn app_sample(g: &AppGroup) -> AppSample {
    AppSample {
        info: AppInfo {
            id: g.id.clone(),
            title: g.title.clone(),
            image: g.image_name.clone(),
            path: g.members.iter().find_map(|m| m.path.clone()),
        },
        cpu: g.cpu_percent as f32,
        memory: g.memory,
        gpu: g.gpu_percent as f32,
        processes: u16::try_from(g.members.len()).unwrap_or(u16::MAX),
    }
}
