//! Actions that change something: ending a process.

use seismo_core::process::ProcessKey;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG, FILETIME, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    GetProcessTimes, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    TerminateProcess, WaitForSingleObject,
};

use crate::handle::ProcessHandle;

/// Whether the current user can open the process to end it. Windows' own system processes
/// can never be opened that way without admin rights, so this tells a real one from a
/// program that only uses its name. Ends nothing.
pub fn user_can_end(pid: u32) -> bool {
    ProcessHandle::open(pid, PROCESS_TERMINATE).is_ok()
}

/// Why a process could not be ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndError {
    /// The process is gone, or its ID now belongs to a different process.
    Exited,
    /// Windows refused: the process belongs to another user or to the system. Running
    /// Seismo as administrator may help.
    NeedsAdmin,
    /// Any other error, with Windows' message.
    Failed(String),
}

/// Exit code given to ended processes, the same as Task Manager uses.
const EXIT_CODE: u32 = 1;

/// Ends one process, but only if it is still the same process: the creation time is
/// checked after opening it, so a reused process ID never ends an unrelated program.
pub fn end_process(key: ProcessKey) -> Result<(), EndError> {
    let process = ProcessHandle::open(
        key.pid,
        PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
    )
    .map_err(classify)?;

    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the handle is open for the whole call and the four pointers are live locals.
    unsafe {
        GetProcessTimes(
            process.raw(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .map_err(classify)?;
    let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    if created != key.create_time {
        return Err(EndError::Exited);
    }
    // A process that has exited can still be opened while another program holds a handle
    // to it; ending it then fails with "access denied", which would wrongly suggest admin.
    // SAFETY: the handle has SYNCHRONIZE access and is open; a zero timeout only polls.
    if unsafe { WaitForSingleObject(process.raw(), 0) } == WAIT_OBJECT_0 {
        return Err(EndError::Exited);
    }

    // SAFETY: the handle was opened with PROCESS_TERMINATE and is open for the whole call.
    unsafe { TerminateProcess(process.raw(), EXIT_CODE) }.map_err(classify)
}

fn classify(e: windows::core::Error) -> EndError {
    match e.code() {
        E_ACCESSDENIED => EndError::NeedsAdmin,
        // OpenProcess fails with "invalid parameter" when no process has that ID.
        E_INVALIDARG => EndError::Exited,
        _ => EndError::Failed(e.message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::read_processes;
    use std::process::{Child, Command};
    use std::time::Duration;

    /// Not a real test: the other tests start this test binary again with this test as a
    /// sleeping helper process they can end.
    #[test]
    #[ignore = "helper process for the end_process tests"]
    fn helper_sleeps() {
        std::thread::sleep(Duration::from_secs(30));
    }

    fn start_helper() -> (Child, ProcessKey) {
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "actions::tests::helper_sleeps",
                "--test-threads=1",
            ])
            .spawn()
            .expect("start helper");
        let pid = child.id();
        let mut buf = Vec::new();
        let sample = read_processes(&mut buf).unwrap();
        let p = sample
            .iter()
            .find(|p| p.pid == pid)
            .expect("helper is listed");
        (child, p.key())
    }

    #[test]
    fn ends_a_running_process() {
        let (mut child, key) = start_helper();
        assert_eq!(end_process(key), Ok(()));
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(EXIT_CODE as i32));
    }

    #[test]
    fn refuses_when_the_id_belongs_to_another_process() {
        let (mut child, key) = start_helper();
        let wrong = ProcessKey {
            pid: key.pid,
            create_time: key.create_time + 1,
        };
        assert_eq!(end_process(wrong), Err(EndError::Exited));
        assert!(
            child.try_wait().unwrap().is_none(),
            "the helper is still running"
        );
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_process_that_is_gone_reports_exited() {
        let (mut child, key) = start_helper();
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(end_process(key), Err(EndError::Exited));
    }

    #[test]
    fn system_processes_report_needs_admin() {
        // PID 4 is the System process; a normal user may not end it.
        let r = end_process(ProcessKey {
            pid: 4,
            create_time: 0,
        });
        assert!(
            matches!(r, Err(EndError::NeedsAdmin) | Err(EndError::Exited)),
            "{r:?}"
        );
    }
}
