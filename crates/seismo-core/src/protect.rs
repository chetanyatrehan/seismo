//! Which processes Seismo refuses to end, and which need an extra warning.
//!
//! Ending some Windows processes crashes or restarts the whole PC. Seismo blocks those.
//! A name alone is not proof, though: malware can call itself `csrss.exe`. So a system name
//! only counts when the file really is in the Windows `System32` folder, and a process with
//! a system name somewhere else can be ended like any other.

use crate::process::Pid;

/// How careful the UI must be before ending a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    /// Can be ended after the usual confirmation.
    Normal,
    /// Can be ended, but the confirmation explains the side effect.
    Caution(&'static str),
    /// Seismo refuses to end it, and says why.
    Blocked(&'static str),
}

/// What the rule needs to know about one process.
#[derive(Clone, Copy, Debug)]
pub struct ProtectionInput<'a> {
    pub pid: Pid,
    pub name: &'a str,
    /// Full path of the exe, if the collector could read it. Some system processes cannot
    /// be opened without admin rights, so this is often `None` for them.
    pub exe_path: Option<&'a str>,
    /// Whether the current user can open the process to end it. Only asked for when the
    /// name is a Windows system name and the path is unknown (see [`needs_end_check`]):
    /// the real system processes can never be opened that way without admin rights, so a
    /// process that can is a program using the name, not Windows. `None` when not checked.
    pub user_can_end: Option<bool>,
    /// Seismo's own process ID.
    pub own_pid: Pid,
    /// The Windows folder, usually `C:\Windows`.
    pub windows_dir: &'a str,
}

const CRASHES_WINDOWS: &str =
    "Windows needs this process. Ending it would crash or restart the PC.";

/// Processes without an exe file. They only exist as part of Windows itself.
const PSEUDO_PROCESSES: [&str; 4] = ["system", "registry", "memory compression", "secure system"];

/// System processes that live in System32 and that Windows cannot run without.
const CRITICAL_IMAGES: [&str; 7] = [
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "smss.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
];

/// Whether [`protection`] needs [`ProtectionInput::user_can_end`] for this process: its name
/// is one of Windows' own and its path is unknown.
pub fn needs_end_check(name: &str, exe_path: Option<&str>) -> bool {
    let name = name.to_lowercase();
    exe_path.is_none()
        && (PSEUDO_PROCESSES.contains(&name.as_str()) || CRITICAL_IMAGES.contains(&name.as_str()))
}

pub fn protection(p: &ProtectionInput<'_>) -> Protection {
    let name = p.name.to_lowercase();

    if p.pid == 0 || p.pid == 4 {
        return Protection::Blocked(CRASHES_WINDOWS);
    }
    // A Windows name with an unknown path: the real process cannot be opened by a normal
    // user, so stay on the safe side, unless this one can be opened to end it, which only
    // a program using the name allows (malware may call itself csrss.exe).
    let opens_like_an_app = p.user_can_end == Some(true);
    if p.exe_path.is_none() && PSEUDO_PROCESSES.contains(&name.as_str()) && !opens_like_an_app {
        return Protection::Blocked(CRASHES_WINDOWS);
    }
    if CRITICAL_IMAGES.contains(&name.as_str()) {
        match p.exe_path {
            // A real system process: block it.
            Some(path) if in_system32(path, p.windows_dir) => {
                return Protection::Blocked(CRASHES_WINDOWS);
            }
            None if !opens_like_an_app => return Protection::Blocked(CRASHES_WINDOWS),
            // A system name outside System32, or one this user can end, is not Windows.
            // Treat it like any other app.
            _ => {}
        }
    }

    if p.pid == p.own_pid {
        return Protection::Caution("This is Seismo itself. It will close.");
    }
    match name.as_str() {
        "dwm.exe" => Protection::Caution(
            "The screen will go blank for a moment while Windows restarts the desktop window manager.",
        ),
        "explorer.exe" => Protection::Caution(
            "The taskbar, Start menu and desktop disappear until Explorer is started again.",
        ),
        "svchost.exe" => Protection::Caution(
            "The Windows services in this process stop. Windows may restart some of them.",
        ),
        _ => Protection::Normal,
    }
}

fn in_system32(path: &str, windows_dir: &str) -> bool {
    let folder = format!("{}\\system32\\", windows_dir.trim_end_matches('\\')).to_lowercase();
    let path = path.to_lowercase();
    // Only files directly in System32, not in a subfolder someone created there.
    path.strip_prefix(&folder)
        .is_some_and(|rest| !rest.is_empty() && !rest.contains('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(pid: Pid, name: &'a str, exe_path: Option<&'a str>) -> ProtectionInput<'a> {
        ProtectionInput {
            pid,
            name,
            exe_path,
            user_can_end: None,
            own_pid: 9999,
            windows_dir: r"C:\Windows",
        }
    }

    fn is_blocked(p: &ProtectionInput<'_>) -> bool {
        matches!(protection(p), Protection::Blocked(_))
    }

    #[test]
    fn the_idle_and_system_processes_are_blocked() {
        assert!(is_blocked(&input(0, "System Idle Process", None)));
        assert!(is_blocked(&input(4, "System", None)));
    }

    #[test]
    fn pseudo_processes_without_a_file_are_blocked() {
        assert!(is_blocked(&input(180, "Registry", None)));
        assert!(is_blocked(&input(2800, "Memory Compression", None)));
    }

    #[test]
    fn real_system_processes_in_system32_are_blocked() {
        assert!(is_blocked(&input(
            700,
            "csrss.exe",
            Some(r"C:\Windows\System32\csrss.exe")
        )));
        assert!(is_blocked(&input(
            900,
            "LSASS.EXE",
            Some(r"c:\windows\system32\lsass.exe")
        )));
    }

    #[test]
    fn system_processes_that_cannot_be_opened_are_blocked() {
        assert!(is_blocked(&input(700, "winlogon.exe", None)));
    }

    #[test]
    fn a_system_name_outside_system32_is_not_protected() {
        let fake = input(
            5000,
            "csrss.exe",
            Some(r"C:\Users\me\AppData\Roaming\csrss.exe"),
        );
        assert_eq!(protection(&fake), Protection::Normal);
        let nested = input(
            5001,
            "csrss.exe",
            Some(r"C:\Windows\System32\evil\csrss.exe"),
        );
        assert_eq!(protection(&nested), Protection::Normal);
    }

    #[test]
    fn a_system_name_this_user_can_end_is_not_protected() {
        // A program named csrss.exe whose path cannot be read (for example a very long one)
        // but which a normal user can open to end: it is not Windows.
        let mut fake = input(5000, "csrss.exe", None);
        assert!(needs_end_check(fake.name, fake.exe_path));
        fake.user_can_end = Some(true);
        assert_eq!(protection(&fake), Protection::Normal);
        let mut pseudo = input(5001, "Registry", None);
        pseudo.user_can_end = Some(true);
        assert_eq!(protection(&pseudo), Protection::Normal);
        // The real one cannot be opened: still blocked.
        let mut real = input(700, "csrss.exe", None);
        real.user_can_end = Some(false);
        assert!(is_blocked(&real));
        // Not asked for when the path is known or the name is not Windows'.
        assert!(!needs_end_check(
            "csrss.exe",
            Some(r"C:\Windows\System32\csrss.exe")
        ));
        assert!(!needs_end_check("notepad.exe", None));
    }

    #[test]
    fn restartable_parts_of_windows_get_a_warning() {
        assert!(matches!(
            protection(&input(1500, "dwm.exe", None)),
            Protection::Caution(_)
        ));
        assert!(matches!(
            protection(&input(1600, "explorer.exe", None)),
            Protection::Caution(_)
        ));
    }

    #[test]
    fn ending_seismo_itself_gets_a_warning() {
        assert!(matches!(
            protection(&input(9999, "seismo.exe", None)),
            Protection::Caution(_)
        ));
    }

    #[test]
    fn ordinary_apps_are_normal() {
        assert_eq!(
            protection(&input(
                4321,
                "chrome.exe",
                Some(r"C:\Program Files\Google\Chrome\chrome.exe")
            )),
            Protection::Normal
        );
    }

    #[test]
    fn the_windows_folder_can_be_on_another_drive() {
        let mut p = input(700, "csrss.exe", Some(r"D:\WIN\System32\csrss.exe"));
        p.windows_dir = r"D:\WIN\";
        assert!(is_blocked(&p));
    }
}
