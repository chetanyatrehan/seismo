//! Startup entries: reading what starts with Windows from the Run keys, the Startup folders
//! and Store apps, and turning them on or off the way Task Manager does. Scheduled tasks are
//! in `tasks`. See `docs/decisions/0003-startup.md`.
//!
//! Every place is in [`Places`], so tests point it at keys and folders of their own and never
//! touch the real startup entries.

use std::path::PathBuf;

use seismo_core::startup::{self, Entry, Source};
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::HSTRING;

use crate::registry::{Key, RegError, Value};

/// A registry key: a root and a path below it.
#[derive(Clone, Debug)]
pub struct RegKey {
    pub root: HKEY,
    pub path: String,
}

impl RegKey {
    fn new(root: HKEY, path: impl Into<String>) -> Self {
        Self {
            root,
            path: path.into(),
        }
    }
}

/// Where startup entries live, and where their on/off state is kept.
#[derive(Clone, Debug)]
pub struct Places {
    pub run_user: RegKey,
    pub run_machine: RegKey,
    pub run_machine32: RegKey,
    pub approved_run_user: RegKey,
    pub approved_run_machine: RegKey,
    pub approved_run32_machine: RegKey,
    pub approved_folder_user: RegKey,
    pub approved_folder_machine: RegKey,
    pub folder_user: Option<PathBuf>,
    pub folder_machine: Option<PathBuf>,
    /// `...\AppModel\SystemAppData`: one key per Store app, with its startup tasks.
    pub store_apps: RegKey,
    /// `...\AppModel\Repository\Packages`: the installed Store packages and their names.
    pub store_packages: RegKey,
}

const CURRENT_VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion";
const APP_MODEL: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel";

impl Places {
    /// The places Windows uses.
    pub fn windows() -> Self {
        let approved = format!(r"{CURRENT_VERSION}\Explorer\StartupApproved");
        let start_menu = r"Microsoft\Windows\Start Menu\Programs\Startup";
        Self {
            run_user: RegKey::new(HKEY_CURRENT_USER, format!(r"{CURRENT_VERSION}\Run")),
            run_machine: RegKey::new(HKEY_LOCAL_MACHINE, format!(r"{CURRENT_VERSION}\Run")),
            run_machine32: RegKey::new(
                HKEY_LOCAL_MACHINE,
                r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            ),
            approved_run_user: RegKey::new(HKEY_CURRENT_USER, format!(r"{approved}\Run")),
            approved_run_machine: RegKey::new(HKEY_LOCAL_MACHINE, format!(r"{approved}\Run")),
            approved_run32_machine: RegKey::new(HKEY_LOCAL_MACHINE, format!(r"{approved}\Run32")),
            approved_folder_user: RegKey::new(
                HKEY_CURRENT_USER,
                format!(r"{approved}\StartupFolder"),
            ),
            approved_folder_machine: RegKey::new(
                HKEY_LOCAL_MACHINE,
                format!(r"{approved}\StartupFolder"),
            ),
            folder_user: std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(start_menu)),
            folder_machine: std::env::var_os("ProgramData")
                .map(|d| PathBuf::from(d).join(start_menu)),
            store_apps: RegKey::new(HKEY_CURRENT_USER, format!(r"{APP_MODEL}\SystemAppData")),
            store_packages: RegKey::new(
                HKEY_CURRENT_USER,
                format!(r"{APP_MODEL}\Repository\Packages"),
            ),
        }
    }

    /// The key that holds `source`'s on/off values, if it has one.
    fn approved(&self, source: Source) -> Option<&RegKey> {
        Some(match source {
            Source::RunUser => &self.approved_run_user,
            Source::RunMachine => &self.approved_run_machine,
            Source::RunMachine32 => &self.approved_run32_machine,
            Source::FolderUser => &self.approved_folder_user,
            Source::FolderMachine => &self.approved_folder_machine,
            Source::StoreApp | Source::Task => return None,
        })
    }
}

/// Why turning an entry on or off failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitchError {
    NeedsAdmin,
    Failed(String),
}

impl From<RegError> for SwitchError {
    fn from(e: RegError) -> Self {
        match e {
            RegError::AccessDenied => SwitchError::NeedsAdmin,
            RegError::NotFound => SwitchError::Failed("the entry is gone".into()),
            RegError::Other(m) => SwitchError::Failed(m),
        }
    }
}

/// Every Run key, Startup folder and Store app entry, in that order. Scheduled tasks are
/// read by `tasks::logon_tasks`.
pub fn entries(places: &Places) -> Vec<Entry> {
    let mut out = Vec::new();
    for (source, run) in [
        (Source::RunUser, &places.run_user),
        (Source::RunMachine, &places.run_machine),
        (Source::RunMachine32, &places.run_machine32),
    ] {
        out.extend(run_entries(places, source, run));
    }
    for (source, folder) in [
        (Source::FolderUser, &places.folder_user),
        (Source::FolderMachine, &places.folder_machine),
    ] {
        if let Some(folder) = folder {
            out.extend(folder_entries(places, source, folder));
        }
    }
    out.extend(store_entries(places));
    out
}

fn approved_values(key: Option<&RegKey>) -> Vec<(String, Vec<u8>)> {
    let Some(key) = key else { return Vec::new() };
    let Ok(k) = Key::open(key.root, &key.path) else {
        return Vec::new();
    };
    k.values()
        .into_iter()
        .filter_map(|(n, v)| match v {
            Value::Binary(b) => Some((n, b)),
            _ => None,
        })
        .collect()
}

fn is_on(approved: &[(String, Vec<u8>)], name: &str) -> bool {
    approved
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .and_then(|(_, b)| startup::approved(b))
        .unwrap_or(true)
}

fn expand(s: &str) -> String {
    startup::expand_env(s, |name| std::env::var(name).ok())
}

fn run_entries(places: &Places, source: Source, run: &RegKey) -> Vec<Entry> {
    let Ok(key) = Key::open(run.root, &run.path) else {
        return Vec::new();
    };
    let approved = approved_values(places.approved(source));
    key.values()
        .into_iter()
        .filter_map(|(name, value)| {
            let Value::Text { text, expand: e } = value else {
                return None;
            };
            let command = if e { expand(&text) } else { text };
            let (program, _) = startup::split_command(&expand(&command));
            Some(Entry {
                id: format!("{}:{name}", prefix(source)),
                source,
                enabled: is_on(&approved, &name),
                switchable: source.user_can_switch(),
                name,
                exe: Some(program).filter(|p| !p.is_empty()),
                command,
            })
        })
        .collect()
}

fn folder_entries(places: &Places, source: Source, folder: &std::path::Path) -> Vec<Entry> {
    let Ok(dir) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let approved = approved_values(places.approved(source));
    let mut out: Vec<Entry> = dir
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            // Windows runs a file whatever its name; one that is not valid text is shown
            // with replacement characters rather than hidden.
            let file = e.file_name().to_string_lossy().into_owned();
            if file.eq_ignore_ascii_case("desktop.ini") {
                return None;
            }
            let path = e.path();
            let (command, exe) = if file.to_ascii_lowercase().ends_with(".lnk") {
                // The shortcut is opened as Windows opens it, with its own arguments and
                // "Start in" folder, even when its target cannot be read (Store apps,
                // installer shortcuts). The target is only used for the icon.
                let target = std::fs::read(&path)
                    .ok()
                    .and_then(|b| startup::parse_lnk(&b))
                    .and_then(|s| s.target)
                    .map(|t| expand(&t))
                    .filter(|t| std::path::Path::new(t).is_absolute());
                let explorer = std::env::var("SystemRoot")
                    .unwrap_or_else(|_| r"C:\Windows".to_string())
                    + r"\explorer.exe";
                (format!("\"{explorer}\" \"{}\"", path.display()), target)
            } else {
                let p = path.display().to_string();
                (format!("\"{p}\""), Some(p))
            };
            let name = file
                .strip_suffix(".lnk")
                .or_else(|| file.strip_suffix(".LNK"))
                .unwrap_or(&file)
                .to_string();
            Some(Entry {
                id: format!("{}:{file}", prefix(source)),
                source,
                enabled: is_on(&approved, &file),
                switchable: source.user_can_switch(),
                name,
                command,
                exe,
            })
        })
        .collect();
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

/// Store apps with a startup task. `State`: 0 off (never turned on), 1 off by the user,
/// 2 on, 3 off by policy, 4 on by policy.
fn store_entries(places: &Places) -> Vec<Entry> {
    let Ok(apps) = Key::open(places.store_apps.root, &places.store_apps.path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for family in apps.subkeys() {
        let family_path = format!(r"{}\{family}", places.store_apps.path);
        let Ok(app) = Key::open(places.store_apps.root, &family_path) else {
            continue;
        };
        for task in app.subkeys() {
            let Ok(t) = Key::open(places.store_apps.root, &format!(r"{family_path}\{task}")) else {
                continue;
            };
            let Some(Value::Dword(state)) = t.value("State") else {
                continue;
            };
            out.push(Entry {
                id: format!("store:{family}\\{task}"),
                source: Source::StoreApp,
                name: store_name(places, &family).unwrap_or_else(|| family_short(&family)),
                command: family.clone(),
                exe: None,
                enabled: matches!(state, 2 | 4),
                switchable: matches!(state, 0..=2),
            });
        }
    }
    out
}

/// `Microsoft.YourPhone_8wekyb3d8bbwe` becomes `Microsoft.YourPhone`.
fn family_short(family: &str) -> String {
    family
        .rsplit_once('_')
        .map_or(family, |(n, _)| n)
        .to_string()
}

/// The display name of a Store app, from its installed package, as Windows resolves it
/// (for example "Phone Link" rather than `Microsoft.YourPhone`).
fn store_name(places: &Places, family: &str) -> Option<String> {
    let (name, publisher) = family.rsplit_once('_')?;
    let packages = Key::open(places.store_packages.root, &places.store_packages.path).ok()?;
    let full = packages
        .subkeys()
        .into_iter()
        .find(|p| p.starts_with(&format!("{name}_")) && p.ends_with(&format!("_{publisher}")))?;
    let package = Key::open(
        places.store_packages.root,
        &format!(r"{}\{full}", places.store_packages.path),
    )
    .ok()?;
    let Some(Value::Text { text, .. }) = package.value("DisplayName") else {
        return None;
    };
    if !text.starts_with('@') && !text.starts_with("ms-resource:") {
        return Some(text).filter(|t| !t.is_empty());
    }
    startup::resource_candidates(&text, &full, name)
        .iter()
        .find_map(|c| load_indirect(c))
}

/// Resolves an indirect string such as `@{Package?ms-resource://...}`.
fn load_indirect(source: &str) -> Option<String> {
    let source = HSTRING::from(source);
    let mut buf = [0u16; 512];
    // SAFETY: `source` lives until the call returns; `buf` is a live local whose length the
    // slice carries.
    unsafe { SHLoadIndirectString(&source, &mut buf, None) }.ok()?;
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
        .filter(|t| !t.is_empty() && !t.starts_with("ms-resource:"))
}

fn prefix(source: Source) -> &'static str {
    match source {
        Source::RunUser => "run-user",
        Source::RunMachine => "run-machine",
        Source::RunMachine32 => "run-machine32",
        Source::FolderUser => "folder-user",
        Source::FolderMachine => "folder-machine",
        Source::StoreApp => "store",
        Source::Task => "task",
    }
}

/// The value name an entry has in its `StartupApproved` key, or its Store task key.
fn approved_name(entry: &Entry) -> &str {
    entry.id.split_once(':').map_or("", |(_, rest)| rest)
}

/// Turns a Run key, Startup folder or Store app entry on or off. Tasks are switched by
/// `tasks::set_task_enabled`.
pub fn set_enabled(places: &Places, entry: &Entry, on: bool) -> Result<(), SwitchError> {
    match entry.source {
        Source::StoreApp => {
            let task_path = format!(r"{}\{}", places.store_apps.path, approved_name(entry));
            let key = Key::open_for_writing(places.store_apps.root, &task_path)?;
            key.set_dword("State", if on { 2 } else { 1 })?;
            Ok(())
        }
        Source::Task => Err(SwitchError::Failed(
            "tasks are switched in Task Scheduler".into(),
        )),
        source => {
            let Some(approved) = places.approved(source) else {
                return Err(SwitchError::Failed("no place to store the setting".into()));
            };
            let key = Key::create(approved.root, &approved.path)?;
            key.set_binary(
                approved_name(entry),
                &startup::approved_value(on, filetime_now()),
            )?;
            Ok(())
        }
    }
}

fn filetime_now() -> u64 {
    // SAFETY: takes no arguments and returns the current time.
    let ft = unsafe { GetSystemTimeAsFileTime() };
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::tests::TestKey;

    /// Places that all point into the test's own key and folder, never at real entries.
    fn test_places(key: &TestKey, folder: &std::path::Path) -> Places {
        let k = |p: &str| RegKey::new(HKEY_CURRENT_USER, format!(r"{}\{p}", key.0));
        Places {
            run_user: k("RunUser"),
            run_machine: k("RunMachine"),
            run_machine32: k("RunMachine32"),
            approved_run_user: k(r"Approved\Run"),
            approved_run_machine: k(r"Approved\RunMachine"),
            approved_run32_machine: k(r"Approved\Run32"),
            approved_folder_user: k(r"Approved\StartupFolder"),
            approved_folder_machine: k(r"Approved\StartupFolderMachine"),
            folder_user: Some(folder.to_path_buf()),
            folder_machine: None,
            store_apps: k("SystemAppData"),
            store_packages: k("Packages"),
        }
    }

    #[test]
    fn placeholder_run_entries_are_read_and_switched_like_task_manager_does() {
        let key = TestKey::new("startup-run");
        let folder =
            std::env::temp_dir().join(format!("seismo-test-startup-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let places = test_places(&key, &folder);
        let run = Key::create(HKEY_CURRENT_USER, &places.run_user.path).unwrap();
        run.set_text(
            "Seismo Test Placeholder",
            r#""C:\Windows\System32\cmd.exe" /c exit"#,
        )
        .unwrap();
        // A placeholder file in the test's own Startup folder.
        std::fs::write(folder.join("Placeholder Script.cmd"), "exit\r\n").unwrap();
        std::fs::write(folder.join("desktop.ini"), "").unwrap();
        // A shortcut whose target cannot be read (as with Store app and installer shortcuts):
        // it is opened through Explorer, so a delay still starts it.
        std::fs::write(folder.join("Placeholder Link.lnk"), b"not a real shortcut").unwrap();
        let link = entries(&places)
            .into_iter()
            .find(|e| e.name == "Placeholder Link")
            .unwrap();
        assert!(
            link.command.to_lowercase().contains(r"\explorer.exe"),
            "{}",
            link.command
        );
        assert!(
            link.command.ends_with(r#"Placeholder Link.lnk""#),
            "{}",
            link.command
        );
        assert_eq!(link.exe, None);
        std::fs::remove_file(folder.join("Placeholder Link.lnk")).unwrap();

        let all = entries(&places);
        let run_entry = all.iter().find(|e| e.source == Source::RunUser).unwrap();
        assert_eq!(run_entry.name, "Seismo Test Placeholder");
        assert_eq!(
            run_entry.exe.as_deref(),
            Some(r"C:\Windows\System32\cmd.exe")
        );
        assert!(run_entry.enabled && run_entry.switchable);
        let file_entry = all.iter().find(|e| e.source == Source::FolderUser).unwrap();
        assert_eq!(file_entry.name, "Placeholder Script.cmd");
        assert_eq!(all.len(), 2, "desktop.ini is not an entry: {all:?}");

        set_enabled(&places, run_entry, false).unwrap();
        set_enabled(&places, file_entry, false).unwrap();
        let all = entries(&places);
        assert!(all.iter().all(|e| !e.enabled));
        // The value is the same 12 bytes Task Manager writes.
        let approved = Key::open(HKEY_CURRENT_USER, &places.approved_run_user.path).unwrap();
        let Some(Value::Binary(b)) = approved.value("Seismo Test Placeholder") else {
            panic!("no approved value")
        };
        assert_eq!(b.len(), 12);
        assert_eq!(b[0], 3);

        set_enabled(&places, run_entry, true).unwrap();
        assert!(
            entries(&places)
                .iter()
                .find(|e| e.source == Source::RunUser)
                .unwrap()
                .enabled
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn placeholder_store_tasks_are_read_and_switched() {
        let key = TestKey::new("startup-store");
        let folder = std::env::temp_dir().join("seismo-test-no-such-folder");
        let places = test_places(&key, &folder);
        let task = Key::create(
            HKEY_CURRENT_USER,
            &format!(
                r"{}\Seismo.Placeholder_abc123\PlaceholderTask",
                places.store_apps.path
            ),
        )
        .unwrap();
        task.set_dword("State", 2).unwrap();
        let locked = Key::create(
            HKEY_CURRENT_USER,
            &format!(
                r"{}\Seismo.Policy_abc123\PolicyTask",
                places.store_apps.path
            ),
        )
        .unwrap();
        locked.set_dword("State", 3).unwrap();
        let pkg = Key::create(
            HKEY_CURRENT_USER,
            &format!(
                r"{}\Seismo.Placeholder_1.0.0.0_x64__abc123",
                places.store_packages.path
            ),
        )
        .unwrap();
        pkg.set_text("DisplayName", "Placeholder App").unwrap();

        let all = entries(&places);
        assert_eq!(all.len(), 2);
        let e = all.iter().find(|e| e.name == "Placeholder App").unwrap();
        assert!(e.enabled && e.switchable);
        let p = all.iter().find(|e| e.name == "Seismo.Policy").unwrap();
        assert!(!p.enabled && !p.switchable);
        set_enabled(&places, e, false).unwrap();
        assert_eq!(task.value("State"), Some(Value::Dword(1)));
    }

    #[test]
    fn missing_places_give_no_entries() {
        let key = TestKey::new("startup-empty");
        let places = test_places(
            &key,
            &std::env::temp_dir().join("seismo-test-no-such-folder"),
        );
        assert!(entries(&places).is_empty());
    }

    /// Prints this PC's startup list, read-only, for a manual check:
    /// `cargo test -p seismo-collect print_startup_list -- --ignored --nocapture`.
    #[test]
    #[ignore = "prints this PC's startup list for a manual check"]
    fn print_startup_list() {
        let mut all = entries(&Places::windows());
        all.extend(crate::tasks::logon_tasks().unwrap_or_default());
        for e in all {
            println!(
                "{:<28} {:<5} {:<5} {} | exe {:?}",
                e.source.label(),
                if e.enabled { "on" } else { "off" },
                if e.switchable { "user" } else { "admin" },
                e.name,
                e.exe
            );
        }
    }

    /// Times what the Startup page reads, read-only:
    /// `cargo test -p seismo-collect --release time_startup_reads -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures read times on this PC"]
    fn time_startup_reads() {
        let t = std::time::Instant::now();
        let events = crate::eventlog::boot_events(None);
        let logs = t.elapsed();
        let t = std::time::Instant::now();
        let n = entries(&Places::windows()).len();
        let reg = t.elapsed();
        let t = std::time::Instant::now();
        let tasks = crate::tasks::logon_tasks().map(|t| t.len()).unwrap_or(0);
        let sched = t.elapsed();
        println!(
            "event logs {logs:?} ({} records), entries {reg:?} ({n}), tasks {sched:?} ({tasks})",
            events.len()
        );
    }

    #[test]
    fn reads_the_real_startup_list_without_changing_it() {
        // Read-only: lists this PC's entries; nothing is written.
        let all = entries(&Places::windows());
        assert!(all.iter().all(|e| !e.id.is_empty()));
    }
}
