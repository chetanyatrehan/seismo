//! Task Scheduler: the scheduled tasks that run at sign-in, and the tasks Seismo makes to
//! start an app a little after sign-in. Task definitions are read and written as XML, so
//! only a few COM calls are needed. COM runs on the calling thread; the app calls these
//! from a worker thread, never from the UI thread.

use seismo_core::startup::{self, Entry, Source};
use windows::Win32::Foundation::{E_ACCESSDENIED, RPC_E_CHANGED_MODE, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::TaskScheduler::{
    IRegisteredTask, ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_ENUM_HIDDEN,
    TASK_LOGON_INTERACTIVE_TOKEN, TaskScheduler,
};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::core::BSTR;

use crate::startup::SwitchError;

/// Windows' own tasks: not shown, they are part of Windows.
const WINDOWS_FOLDER: &str = r"\Microsoft\Windows\";

/// COM for this thread, while it lives.
struct Com {
    owned: bool,
}

impl Com {
    fn init() -> windows::core::Result<Com> {
        // SAFETY: initialises COM for this thread; balanced by CoUninitialize in Drop when
        // it succeeded. A thread already in another apartment keeps it (RPC_E_CHANGED_MODE),
        // which works for Task Scheduler too.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            return Ok(Com { owned: false });
        }
        hr.ok()?;
        Ok(Com { owned: true })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balances the successful CoInitializeEx in `init`, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn service() -> windows::core::Result<ITaskService> {
    // SAFETY: creates the Task Scheduler object; COM is initialised on this thread.
    let service: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }?;
    let empty = VARIANT::default();
    // SAFETY: empty variants connect to this PC as the current user.
    unsafe { service.Connect(&empty, &empty, &empty, &empty) }?;
    Ok(service)
}

fn index(i: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: i },
            }),
        },
    }
}

fn folder(service: &ITaskService, path: &str) -> windows::core::Result<ITaskFolder> {
    // SAFETY: `service` is connected; the path is a live BSTR.
    unsafe { service.GetFolder(&BSTR::from(path)) }
}

/// The tasks in one folder (not its subfolders).
fn tasks_in(f: &ITaskFolder) -> Vec<IRegisteredTask> {
    // SAFETY: `f` is a live folder; hidden tasks are included.
    let Ok(all) = (unsafe { f.GetTasks(TASK_ENUM_HIDDEN.0) }) else {
        return Vec::new();
    };
    // SAFETY: `all` is a live collection.
    let count = unsafe { all.Count() }.unwrap_or(0);
    // Collections count from 1.
    (1..=count)
        // SAFETY: `i` is within 1..=count.
        .filter_map(|i| unsafe { all.get_Item(&index(i)) }.ok())
        .collect()
}

/// Every folder below `f`, depth first, with `f` first.
fn folders_below(f: ITaskFolder) -> Vec<ITaskFolder> {
    let mut out = Vec::new();
    let mut stack = vec![f];
    while let Some(f) = stack.pop() {
        // SAFETY: `f` is a live folder.
        if let Ok(subs) = unsafe { f.GetFolders(0) } {
            // SAFETY: `subs` is a live collection.
            let count = unsafe { subs.Count() }.unwrap_or(0);
            for i in 1..=count {
                // SAFETY: `i` is within 1..=count.
                if let Ok(sub) = unsafe { subs.get_Item(&index(i)) } {
                    stack.push(sub);
                }
            }
        }
        out.push(f);
        // A bound against an endless walk, far above any real Task Scheduler.
        if out.len() > 20_000 {
            break;
        }
    }
    out
}

fn text(b: windows::core::Result<BSTR>) -> String {
    b.map(|b| b.to_string()).unwrap_or_default()
}

/// Scheduled tasks that run at sign-in, except Windows' own and Seismo's delay tasks. Any
/// other task in Seismo's folder is listed like any task, so nothing can hide there.
pub fn logon_tasks() -> windows::core::Result<Vec<Entry>> {
    let _com = Com::init()?;
    let service = service()?;
    let seismo = format!(r"\{}\", startup::DELAY_FOLDER);
    let mut out = Vec::new();
    for f in folders_below(folder(&service, r"\")?) {
        // SAFETY: `f` is a live folder.
        let path = text(unsafe { f.Path() });
        let path_slash = format!("{}\\", path.trim_end_matches('\\'));
        if path_slash.starts_with(WINDOWS_FOLDER) {
            continue;
        }
        let in_seismo = path_slash.eq_ignore_ascii_case(&seismo);
        for t in tasks_in(&f) {
            // SAFETY: `t` is a live registered task.
            let xml = text(unsafe { t.Xml() });
            if in_seismo && startup::read_delay_task(&xml).is_some() {
                continue;
            }
            let Some(command) = startup::read_logon_task(&xml) else {
                continue;
            };
            // SAFETY: as above.
            let task_path = text(unsafe { t.Path() });
            // SAFETY: as above.
            let enabled = unsafe { t.Enabled() }.is_ok_and(|v| v.as_bool());
            let (program, _) =
                startup::split_command(&startup::expand_env(&command, |n| std::env::var(n).ok()));
            out.push(Entry {
                id: format!("task:{task_path}"),
                source: Source::Task,
                // SAFETY: as above.
                name: startup::task_display_name(&text(unsafe { t.Name() })),
                exe: Some(program).filter(|p| !p.is_empty()),
                command,
                enabled,
                // Whether this user may change it shows when they try.
                switchable: true,
            });
        }
    }
    Ok(out)
}

/// Turns a scheduled task on or off.
pub fn set_task_enabled(task_path: &str, on: bool) -> Result<(), SwitchError> {
    let fail = |e: windows::core::Error| {
        if e.code() == E_ACCESSDENIED {
            SwitchError::NeedsAdmin
        } else {
            SwitchError::Failed(e.message())
        }
    };
    let _com = Com::init().map_err(fail)?;
    let service = service().map_err(fail)?;
    let (dir, name) = task_path.rsplit_once('\\').unwrap_or(("", task_path));
    let f = folder(&service, if dir.is_empty() { r"\" } else { dir }).map_err(fail)?;
    // SAFETY: `f` is a live folder; the name is a live BSTR.
    let task = unsafe { f.GetTask(&BSTR::from(name)) }.map_err(fail)?;
    let value = if on { VARIANT_TRUE } else { VARIANT_FALSE };
    // SAFETY: `task` is a live registered task.
    unsafe { task.SetEnabled(value) }.map_err(fail)
}

/// A delay task Seismo made: its name, the entry it starts and the delay in seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delay {
    pub task_name: String,
    pub entry_id: String,
    pub seconds: u32,
}

/// Seismo's delay tasks in `folder_name` (normally [`startup::DELAY_FOLDER`]). A missing
/// folder means none.
pub fn delays(folder_name: &str) -> windows::core::Result<Vec<Delay>> {
    let _com = Com::init()?;
    let service = service()?;
    let Ok(f) = folder(&service, &format!(r"\{folder_name}")) else {
        return Ok(Vec::new());
    };
    Ok(tasks_in(&f)
        .into_iter()
        .filter_map(|t| {
            // SAFETY: `t` is a live registered task.
            let (entry_id, seconds) = startup::read_delay_task(&text(unsafe { t.Xml() }))?;
            Some(Delay {
                // SAFETY: as above.
                task_name: text(unsafe { t.Name() }),
                entry_id,
                seconds,
            })
        })
        .collect())
}

/// Registers (or replaces) a task in `folder_name` from its XML definition, creating the
/// folder if needed. The task runs as the current user without admin rights.
pub fn add_task(folder_name: &str, task_name: &str, xml: &str) -> windows::core::Result<()> {
    let _com = Com::init()?;
    let service = service()?;
    let f = match folder(&service, &format!(r"\{folder_name}")) {
        Ok(f) => f,
        Err(_) => {
            let root = folder(&service, r"\")?;
            // SAFETY: `root` is a live folder; the name is a live BSTR; an empty variant
            // keeps the default security.
            unsafe { root.CreateFolder(&BSTR::from(folder_name), &VARIANT::default()) }?
        }
    };
    let empty = VARIANT::default();
    // SAFETY: `f` is a live folder; the name and XML are live BSTRs; empty variants mean the
    // current user with no password, which the interactive-token logon type uses.
    unsafe {
        f.RegisterTask(
            &BSTR::from(task_name),
            &BSTR::from(xml),
            TASK_CREATE_OR_UPDATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )
    }?;
    Ok(())
}

/// Deletes a task from `folder_name`, and the folder too once it is empty. A missing task
/// is not an error.
pub fn remove_task(folder_name: &str, task_name: &str) -> windows::core::Result<()> {
    let _com = Com::init()?;
    let service = service()?;
    let Ok(f) = folder(&service, &format!(r"\{folder_name}")) else {
        return Ok(());
    };
    // SAFETY: `f` is a live folder; the name is a live BSTR.
    if let Err(e) = unsafe { f.DeleteTask(&BSTR::from(task_name), 0) }
        && e.code() != windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult()
    {
        return Err(e);
    }
    if tasks_in(&f).is_empty() {
        let root = folder(&service, r"\")?;
        // SAFETY: `root` is a live folder; the folder name is a live BSTR. Failing to delete
        // an empty folder is harmless.
        let _ = unsafe { root.DeleteFolder(&BSTR::from(folder_name), 0) };
    }
    Ok(())
}

/// The current user as Task Scheduler names them: `COMPUTER\user` or `DOMAIN\user`.
pub fn current_user() -> Option<String> {
    let user = std::env::var("USERNAME").ok()?;
    let domain = std::env::var("USERDOMAIN").ok()?;
    Some(format!("{domain}\\{user}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A placeholder task in a folder of the test's own: it runs `cmd.exe /c exit`, which
    /// does nothing, and is deleted with its folder at the end.
    #[test]
    fn placeholder_delay_tasks_are_added_found_and_removed() {
        let folder_name = format!("SeismoTest-{}", std::process::id());
        let user = current_user().unwrap();
        let task = startup::delay_task_name(
            "Seismo Test Placeholder",
            "run-user:Seismo Test Placeholder",
        );
        let xml = startup::delay_task_xml(
            &user,
            "run-user:Seismo Test Placeholder",
            "Seismo Test Placeholder",
            r"C:\Windows\System32\cmd.exe",
            "/c exit",
            None,
            60,
        );
        add_task(&folder_name, &task, &xml).unwrap();
        // Adding again replaces it.
        add_task(&folder_name, &task, &xml).unwrap();
        let found = delays(&folder_name).unwrap();
        assert_eq!(
            found,
            vec![Delay {
                task_name: task.clone(),
                entry_id: "run-user:Seismo Test Placeholder".into(),
                seconds: 60
            }]
        );
        // The test's own task can be turned off and on.
        let path = format!(r"\{folder_name}\{task}");
        set_task_enabled(&path, false).unwrap();
        set_task_enabled(&path, true).unwrap();
        remove_task(&folder_name, &task).unwrap();
        remove_task(&folder_name, &task).unwrap();
        assert!(delays(&folder_name).unwrap().is_empty());
    }

    #[test]
    fn lists_sign_in_tasks_without_changing_them() {
        // Read-only.
        let tasks = logon_tasks().unwrap();
        assert!(tasks.iter().all(|t| t.id.starts_with(r"task:\")));
        assert!(
            tasks
                .iter()
                .all(|t| !t.id.starts_with(r"task:\Microsoft\Windows\"))
        );
    }
}
