//! Reading and changing a process's priority class.

use seismo_core::process::{Pid, ProcessKey};
use windows::Win32::Foundation::{E_ACCESSDENIED, FILETIME};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass, GetProcessTimes,
    HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, SetPriorityClass,
};

use crate::actions::EndError;
use crate::handle::ProcessHandle;

/// Windows priority classes Seismo offers. "Realtime" is left out on purpose: it can starve
/// the mouse, keyboard and disk drivers and freeze the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

impl Priority {
    pub const ALL: [Priority; 5] = [
        Priority::High,
        Priority::AboveNormal,
        Priority::Normal,
        Priority::BelowNormal,
        Priority::Low,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::BelowNormal => "Below normal",
            Priority::Normal => "Normal",
            Priority::AboveNormal => "Above normal",
            Priority::High => "High",
        }
    }

    fn class(self) -> PROCESS_CREATION_FLAGS {
        match self {
            Priority::Low => IDLE_PRIORITY_CLASS,
            Priority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
            Priority::Normal => NORMAL_PRIORITY_CLASS,
            Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
            Priority::High => HIGH_PRIORITY_CLASS,
        }
    }
}

/// The current priority class as a label, or `None` if the process cannot be opened.
/// "Realtime" is reported as such even though Seismo does not offer it.
pub fn priority_label(pid: Pid) -> Option<&'static str> {
    let process = ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    // SAFETY: the handle is open with query rights for the whole call.
    let class = unsafe { GetPriorityClass(process.raw()) };
    let label = match PROCESS_CREATION_FLAGS(class) {
        c if c == IDLE_PRIORITY_CLASS => "Low",
        c if c == BELOW_NORMAL_PRIORITY_CLASS => "Below normal",
        c if c == NORMAL_PRIORITY_CLASS => "Normal",
        c if c == ABOVE_NORMAL_PRIORITY_CLASS => "Above normal",
        c if c == HIGH_PRIORITY_CLASS => "High",
        PROCESS_CREATION_FLAGS(0) => return None,
        _ => "Realtime",
    };
    Some(label)
}

/// Sets the priority of one process, after checking it is still the same process.
pub fn set_priority(key: ProcessKey, priority: Priority) -> Result<(), EndError> {
    let process = ProcessHandle::open(
        key.pid,
        PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
    )
    .map_err(classify)?;
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the handle is open and the four pointers are live locals.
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
    if ((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
        != key.create_time
    {
        return Err(EndError::Exited);
    }
    // SAFETY: the handle has PROCESS_SET_INFORMATION and is open for the whole call.
    unsafe { SetPriorityClass(process.raw(), priority.class()) }.map_err(classify)
}

fn classify(e: windows::core::Error) -> EndError {
    match e.code() {
        E_ACCESSDENIED => EndError::NeedsAdmin,
        windows::Win32::Foundation::E_INVALIDARG => EndError::Exited,
        _ => EndError::Failed(e.message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::read_processes;

    #[test]
    fn changes_and_restores_this_process_priority() {
        let me = std::process::id();
        let before = priority_label(me).expect("a process can read its own priority");
        let mut buf = Vec::new();
        let key = read_processes(&mut buf)
            .unwrap()
            .into_iter()
            .find(|p| p.pid == me)
            .unwrap()
            .key();
        set_priority(key, Priority::BelowNormal).unwrap();
        assert_eq!(priority_label(me), Some("Below normal"));
        set_priority(key, Priority::Normal).unwrap();
        assert_eq!(priority_label(me), Some("Normal"));
        assert!(!before.is_empty());
    }

    #[test]
    fn a_wrong_creation_time_changes_nothing() {
        let me = std::process::id();
        let wrong = ProcessKey {
            pid: me,
            create_time: 1,
        };
        assert_eq!(set_priority(wrong, Priority::Low), Err(EndError::Exited));
        assert_ne!(priority_label(me), Some("Low"));
    }
}
