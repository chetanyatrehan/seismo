//! Startup entries: what starts with Windows, and the rules for turning it on, off or
//! starting it later. Pure functions; the collector does the reading and writing. See
//! `docs/decisions/0003-startup.md`.

use crate::xml;

/// Where a startup entry lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// `HKCU\...\Run`.
    RunUser,
    /// `HKLM\...\Run`.
    RunMachine,
    /// `HKLM\Software\WOW6432Node\...\Run`, for 32-bit apps.
    RunMachine32,
    /// The user's Startup folder.
    FolderUser,
    /// The all-users Startup folder.
    FolderMachine,
    /// A Store app's startup task.
    StoreApp,
    /// A scheduled task that runs at sign-in.
    Task,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::RunUser => "Run key · you",
            Source::RunMachine => "Run key · all users",
            Source::RunMachine32 => "Run key · all users, 32-bit",
            Source::FolderUser => "Startup folder · you",
            Source::FolderMachine => "Startup folder · all users",
            Source::StoreApp => "Store app",
            Source::Task => "Task at sign-in",
        }
    }

    /// Whether a normal user may turn entries of this source on and off. For tasks it
    /// depends on the task, so the collector says.
    pub fn user_can_switch(self) -> bool {
        matches!(
            self,
            Source::RunUser | Source::FolderUser | Source::StoreApp | Source::Task
        )
    }

    /// Whether Seismo can start entries of this source later instead.
    pub fn can_delay(self) -> bool {
        matches!(self, Source::RunUser | Source::FolderUser)
    }
}

/// One thing that starts with Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Stable across reads, for example `run-user:OneDrive`.
    pub id: String,
    pub source: Source,
    /// What the user sees: the value name, the shortcut name, the app or task name.
    pub name: String,
    /// The program and its arguments that start it: for a shortcut, Explorer opening the
    /// shortcut, so its own arguments and "Start in" folder apply.
    pub command: String,
    /// The exe file, when known, for the icon and to match it with its launch at sign-in.
    pub exe: Option<String>,
    pub enabled: bool,
    /// Whether this user may turn it on and off.
    pub switchable: bool,
}

/// What a `StartupApproved` value says: `Some(true)` on, `Some(false)` off, `None` if the
/// value is missing or empty (then the entry is on). The first byte is even when on (2, 6)
/// and odd when off (3, 7).
pub fn approved(bytes: &[u8]) -> Option<bool> {
    bytes.first().map(|b| b & 1 == 0)
}

/// The 12-byte `StartupApproved` value Task Manager writes: 2 for on, or 3 and the time it
/// was turned off (a FILETIME).
pub fn approved_value(enabled: bool, filetime_now: u64) -> [u8; 12] {
    let mut v = [0u8; 12];
    if enabled {
        v[0] = 2;
    } else {
        v[0] = 3;
        v[4..12].copy_from_slice(&filetime_now.to_le_bytes());
    }
    v
}

/// Splits a command line into the program and its arguments. The program is quoted, or
/// runs up to `.exe` (paths in Run keys are often unquoted and contain spaces), or up to
/// the first space.
pub fn split_command(command: &str) -> (String, String) {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        return match rest.find('"') {
            Some(end) => (rest[..end].to_string(), rest[end + 1..].trim().to_string()),
            None => (rest.to_string(), String::new()),
        };
    }
    let lower = c.to_ascii_lowercase();
    if let Some(i) = lower.find(".exe") {
        let end = i + 4;
        if c[end..].is_empty() || c[end..].starts_with(' ') {
            return (c[..end].to_string(), c[end..].trim().to_string());
        }
    }
    match c.split_once(' ') {
        Some((p, a)) => (p.to_string(), a.trim().to_string()),
        None => (c.to_string(), String::new()),
    }
}

/// Replaces `%NAME%` with `lookup(NAME)`. Unknown names stay as they are.
pub fn expand_env(s: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What a shortcut (`.lnk`) file points to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shortcut {
    pub target: Option<String>,
    pub arguments: String,
    pub working_dir: Option<String>,
}

/// Reads a shortcut file, following the Shell Link format (MS-SHLLINK): the target from
/// the LinkInfo block or the environment-variable block, and the arguments and working
/// folder from the string data. Every read is bounds-checked.
pub fn parse_lnk(b: &[u8]) -> Option<Shortcut> {
    let u16_at = |at: usize| -> Option<u16> {
        Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
    };
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
    };
    const HEADER: usize = 0x4C;
    if u32_at(0)? != HEADER as u32 {
        return None;
    }
    let flags = u32_at(0x14)?;
    const HAS_ID_LIST: u32 = 0x1;
    const HAS_LINK_INFO: u32 = 0x2;
    const HAS_NAME: u32 = 0x4;
    const HAS_RELATIVE_PATH: u32 = 0x8;
    const HAS_WORKING_DIR: u32 = 0x10;
    const HAS_ARGUMENTS: u32 = 0x20;
    const HAS_ICON_LOCATION: u32 = 0x40;
    const IS_UNICODE: u32 = 0x80;

    let mut at = HEADER;
    if flags & HAS_ID_LIST != 0 {
        at = at.checked_add(2 + usize::from(u16_at(at)?))?;
    }
    let mut target = None;
    if flags & HAS_LINK_INFO != 0 {
        let info = at;
        let size = u32_at(info)? as usize;
        let header_size = u32_at(info + 4)? as usize;
        let info_flags = u32_at(info + 8)?;
        if info_flags & 1 != 0 {
            // A local path: a base path and a suffix, as Unicode if the header is long
            // enough to hold their offsets, else as ANSI.
            let (base, suffix) = if header_size >= 0x24 {
                let base_off = u32_at(info + 0x1C)? as usize;
                let suffix_off = u32_at(info + 0x20)? as usize;
                (
                    utf16z(b, info.checked_add(base_off)?),
                    utf16z(b, info.checked_add(suffix_off)?),
                )
            } else {
                let base_off = u32_at(info + 0x10)? as usize;
                let suffix_off = u32_at(info + 0x18)? as usize;
                (
                    ansiz(b, info.checked_add(base_off)?),
                    ansiz(b, info.checked_add(suffix_off)?),
                )
            };
            if let Some(base) = base.filter(|s| !s.is_empty()) {
                target = Some(format!("{base}{}", suffix.unwrap_or_default()));
            }
        }
        at = info.checked_add(size)?;
    }

    // String data: each is a count of characters, then the characters.
    let unicode = flags & IS_UNICODE != 0;
    let read_string = |at: &mut usize| -> Option<String> {
        let n = usize::from(u16_at(*at)?);
        *at += 2;
        let s = if unicode {
            let bytes = b.get(*at..at.checked_add(n * 2)?)?;
            *at += n * 2;
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            let bytes = b.get(*at..at.checked_add(n)?)?;
            *at += n;
            bytes.iter().map(|&c| char::from(c)).collect()
        };
        Some(s)
    };
    let mut shortcut = Shortcut::default();
    let mut relative = None;
    for (flag, slot) in [
        (HAS_NAME, 0),
        (HAS_RELATIVE_PATH, 1),
        (HAS_WORKING_DIR, 2),
        (HAS_ARGUMENTS, 3),
        (HAS_ICON_LOCATION, 4),
    ] {
        if flags & flag == 0 {
            continue;
        }
        let s = read_string(&mut at)?;
        match slot {
            1 => relative = Some(s),
            2 => shortcut.working_dir = Some(s).filter(|s| !s.is_empty()),
            3 => shortcut.arguments = s,
            _ => {}
        }
    }

    // Extra data blocks: the environment-variable block holds the target when the
    // shortcut was made with a path such as %ProgramFiles%\App\app.exe.
    if target.is_none() {
        let mut block = at;
        while let Some(size) = u32_at(block).map(|s| s as usize) {
            if size < 4 {
                break;
            }
            if u32_at(block + 4) == Some(0xA000_0001) && size >= 0x314 {
                target = utf16z(b, block + 0x10C).filter(|s| !s.is_empty());
                break;
            }
            block = block.checked_add(size)?;
        }
    }
    shortcut.target = target.or(relative);
    Some(shortcut)
}

fn utf16z(b: &[u8], at: usize) -> Option<String> {
    let mut units = Vec::new();
    let mut i = at;
    loop {
        let u = u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?);
        if u == 0 {
            break;
        }
        units.push(u);
        i += 2;
        if units.len() > 32_768 {
            return None;
        }
    }
    Some(String::from_utf16_lossy(&units))
}

fn ansiz(b: &[u8], at: usize) -> Option<String> {
    let rest = b.get(at..)?;
    let end = rest.iter().position(|&c| c == 0)?;
    Some(rest[..end].iter().map(|&c| char::from(c)).collect())
}

/// The ways to ask Windows for a Store app's display name, most likely first. Package
/// manifests write it as `ms-resource:Key`, `ms-resource:/Path/Key` or a full
/// `ms-resource://Package/Path/Key`; Windows resolves `@{FullName?ms-resource://...}`.
pub fn resource_candidates(display_name: &str, full_name: &str, package_name: &str) -> Vec<String> {
    if display_name.starts_with('@') {
        return vec![display_name.to_string()];
    }
    let Some(rest) = display_name.strip_prefix("ms-resource:") else {
        return Vec::new();
    };
    let wrap = |uri: String| format!("@{{{full_name}?{uri}}}");
    if rest.starts_with("//") {
        return vec![wrap(display_name.to_string())];
    }
    if let Some(path) = rest.strip_prefix('/') {
        return vec![wrap(format!("ms-resource://{package_name}/{path}"))];
    }
    vec![
        wrap(format!("ms-resource://{package_name}/Resources/{rest}")),
        wrap(format!("ms-resource://{package_name}/{rest}")),
    ]
}

/// A scheduled task's name without the user's security ID that some apps add, for
/// example `OneDrive Startup Task-S-1-5-21-...-1001` becomes `OneDrive Startup Task`.
pub fn task_display_name(name: &str) -> String {
    match name.find("-S-1-5-") {
        Some(i) if i > 0 => name[..i].trim().to_string(),
        _ => name.to_string(),
    }
}

/// The folder in Task Scheduler that holds Seismo's tasks.
pub const DELAY_FOLDER: &str = "Seismo";
/// The text in each delay task that marks it as Seismo's, followed by the entry's ID.
const DELAY_MARK: &str = "seismo-delay:";

/// The task name for delaying an entry: its name, which people recognise, and a code made
/// from its ID, so two entries with the same name (a Run value and a shortcut, say) never
/// share a task. Task Scheduler does not allow `\ / : * ? " < > |` in names.
pub fn delay_task_name(entry_name: &str, entry_id: &str) -> String {
    let clean: String = entry_name
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    format!(
        "Delayed startup - {} ({:08x})",
        clean.trim(),
        fnv1a(entry_id)
    )
}

/// A 32-bit FNV-1a hash: stable across runs and versions, unlike Rust's default hasher.
fn fnv1a(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// A task definition that starts `program` with `arguments`, `seconds` after the user signs
/// in, as that user, without admin rights.
pub fn delay_task_xml(
    user: &str,
    entry_id: &str,
    entry_name: &str,
    program: &str,
    arguments: &str,
    working_dir: Option<&str>,
    seconds: u32,
) -> String {
    let e = escape;
    let working = working_dir
        .map(|w| format!("<WorkingDirectory>{}</WorkingDirectory>", e(w)))
        .unwrap_or_default();
    let args = if arguments.is_empty() {
        String::new()
    } else {
        format!("<Arguments>{}</Arguments>", e(arguments))
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>Seismo</Author>
    <Description>Starts {name} {seconds} seconds after you sign in, instead of at sign-in. Made by Seismo; undo the delay in Seismo's Startup page, or delete this task.</Description>
    <Documentation>{mark}{id}</Documentation>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>PT{seconds}S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <Priority>5</Priority>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{program}</Command>{args}{working}
    </Exec>
  </Actions>
</Task>
"#,
        name = e(entry_name),
        mark = DELAY_MARK,
        id = e(entry_id),
        user = e(user),
        program = e(program),
    )
}

/// The entry ID and delay of one of Seismo's delay tasks, or `None` if the task is not one.
pub fn read_delay_task(task_xml: &str) -> Option<(String, u32)> {
    let t = xml::parse(task_xml)?;
    let id = t
        .path(&["RegistrationInfo", "Documentation"])?
        .text()
        .strip_prefix(DELAY_MARK)?
        .to_string();
    let seconds = t
        .descendants("LogonTrigger")
        .first()
        .and_then(|l| l.child("Delay"))
        .and_then(|d| duration_seconds(&d.text()))
        .unwrap_or(0);
    Some((id, seconds))
}

/// What Seismo shows of a scheduled task that runs at sign-in, or `None` if the task has no
/// sign-in trigger.
pub fn read_logon_task(task_xml: &str) -> Option<String> {
    let t = xml::parse(task_xml)?;
    t.descendants("LogonTrigger").first()?;
    let exec = t.descendants("Exec").into_iter().next();
    Some(match exec {
        Some(x) => {
            let program = x
                .child("Command")
                .map(xml::Element::text)
                .unwrap_or_default();
            let args = x
                .child("Arguments")
                .map(xml::Element::text)
                .unwrap_or_default();
            if args.is_empty() {
                program
            } else {
                format!("{program} {args}")
            }
        }
        // A COM handler or another kind of action: no command to show.
        None => String::new(),
    })
}

/// An ISO 8601 duration such as `PT60S`, `PT1M30S` or `PT2H`, in seconds.
pub fn duration_seconds(s: &str) -> Option<u32> {
    let t = s.strip_prefix("PT")?;
    let mut total: u32 = 0;
    let mut number = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let n: u32 = number.parse().ok()?;
        number.clear();
        total = total.checked_add(match c {
            'H' => n.checked_mul(3600)?,
            'M' => n.checked_mul(60)?,
            'S' => n,
            _ => return None,
        })?;
    }
    number.is_empty().then_some(total)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_values() {
        assert_eq!(approved(&[2, 0, 0, 0]), Some(true));
        assert_eq!(approved(&[6]), Some(true));
        assert_eq!(approved(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]), Some(false));
        assert_eq!(approved(&[7]), Some(false));
        assert_eq!(approved(&[]), None);
        let off = approved_value(false, 0x0102_0304_0506_0708);
        assert_eq!(off[0], 3);
        assert_eq!(&off[4..], &[8, 7, 6, 5, 4, 3, 2, 1]);
        assert_eq!(
            approved_value(true, 99),
            [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn commands_split_into_program_and_arguments() {
        let cases = [
            (
                r#""C:\Program Files\App\app.exe" --min"#,
                r"C:\Program Files\App\app.exe",
                "--min",
            ),
            (
                r"C:\Program Files\App\app.exe /background",
                r"C:\Program Files\App\app.exe",
                "/background",
            ),
            (
                r"C:\Windows\System32\SecurityHealthSystray.exe",
                r"C:\Windows\System32\SecurityHealthSystray.exe",
                "",
            ),
            (
                "rundll32.exe shell32.dll,Control_RunDLL",
                "rundll32.exe",
                "shell32.dll,Control_RunDLL",
            ),
            (r#""C:\A\b.exe"#, r"C:\A\b.exe", ""),
            ("notepad", "notepad", ""),
            (r"C:\x.exes\y.exe z", r"C:\x.exes\y.exe", "z"),
        ];
        for (command, program, args) in cases {
            assert_eq!(
                split_command(command),
                (program.to_string(), args.to_string()),
                "{command}"
            );
        }
    }

    #[test]
    fn environment_variables_expand() {
        let lookup = |n: &str| match n {
            "ProgramFiles" => Some(r"C:\Program Files".to_string()),
            _ => None,
        };
        assert_eq!(
            expand_env(r"%ProgramFiles%\App\a.exe", lookup),
            r"C:\Program Files\App\a.exe"
        );
        assert_eq!(expand_env("%Nope%\\a 100% %", lookup), "%Nope%\\a 100% %");
        assert_eq!(expand_env("%%", lookup), "%%");
    }

    /// Builds a shortcut file the way Windows writes one: a LinkInfo block with a Unicode
    /// local path, and Unicode arguments and working folder.
    fn lnk(target: &str, args: &str, dir: &str) -> Vec<u8> {
        let utf16z = |s: &str| -> Vec<u8> {
            s.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect()
        };
        let counted = |s: &str| -> Vec<u8> {
            let units: Vec<u16> = s.encode_utf16().collect();
            let mut v = (units.len() as u16).to_le_bytes().to_vec();
            v.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            v
        };
        let mut b = vec![0u8; 0x4C];
        b[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        // LinkInfo, working dir, arguments, Unicode.
        b[0x14..0x18].copy_from_slice(&(0x2u32 | 0x10 | 0x20 | 0x80).to_le_bytes());
        let base = utf16z(target);
        let header = 0x24usize;
        let mut info = vec![0u8; header];
        info.extend(b"\0"); // ANSI base path (empty)
        info.extend(b"\0"); // ANSI suffix (empty)
        let base_off = info.len();
        info.extend(&base);
        let suffix_off = info.len();
        info.extend(utf16z(""));
        let size = info.len() as u32;
        info[0..4].copy_from_slice(&size.to_le_bytes());
        info[4..8].copy_from_slice(&(header as u32).to_le_bytes());
        info[8..12].copy_from_slice(&1u32.to_le_bytes());
        info[0x10..0x14].copy_from_slice(&(header as u32).to_le_bytes());
        info[0x18..0x1C].copy_from_slice(&(header as u32 + 1).to_le_bytes());
        info[0x1C..0x20].copy_from_slice(&(base_off as u32).to_le_bytes());
        info[0x20..0x24].copy_from_slice(&(suffix_off as u32).to_le_bytes());
        b.extend(info);
        b.extend(counted(dir));
        b.extend(counted(args));
        b.extend(0u32.to_le_bytes());
        b
    }

    #[test]
    fn shortcuts_give_their_target_arguments_and_folder() {
        let b = lnk(
            r"C:\Program Files\App\app.exe",
            "--tray",
            r"C:\Program Files\App",
        );
        let s = parse_lnk(&b).unwrap();
        assert_eq!(s.target.as_deref(), Some(r"C:\Program Files\App\app.exe"));
        assert_eq!(s.arguments, "--tray");
        assert_eq!(s.working_dir.as_deref(), Some(r"C:\Program Files\App"));
    }

    #[test]
    fn damaged_shortcuts_never_panic() {
        let b = lnk(r"C:\a.exe", "x", r"C:\");
        for len in 0..b.len() {
            let _ = parse_lnk(&b[..len]);
        }
        for i in 0..b.len() {
            let mut d = b.clone();
            d[i] = 0xFF;
            let _ = parse_lnk(&d);
        }
        assert_eq!(parse_lnk(b"not a shortcut"), None);
    }

    #[test]
    fn delay_tasks_round_trip_and_escape() {
        let xml = delay_task_xml(
            r"PC\Chetan",
            "run-user:Tom & Jerry",
            "Tom & Jerry <beta>",
            r"C:\Apps\tj.exe",
            "--min \"x\"",
            Some(r"C:\Apps"),
            60,
        );
        assert_eq!(
            read_delay_task(&xml),
            Some(("run-user:Tom & Jerry".to_string(), 60))
        );
        let t = xml::parse(&xml).unwrap();
        assert_eq!(
            t.path(&["Actions", "Exec", "Arguments"]).unwrap().text(),
            "--min \"x\""
        );
        assert_eq!(
            t.path(&["Principals", "Principal", "LogonType"])
                .unwrap()
                .text(),
            "InteractiveToken"
        );
        // A task that is not Seismo's is not read as one.
        let other = xml.replace("seismo-delay:", "something else:");
        assert_eq!(read_delay_task(&other), None);
        assert_eq!(
            read_logon_task(&xml).as_deref(),
            Some("C:\\Apps\\tj.exe --min \"x\"")
        );
    }

    #[test]
    fn task_names_have_no_forbidden_characters() {
        assert_eq!(
            delay_task_name(r#"A\B/C:D*E?F"G<H>I|J"#, "run-user:x"),
            format!(
                "Delayed startup - A B C D E F G H I J ({:08x})",
                fnv1a("run-user:x")
            )
        );
        // The same name from two places gives two tasks.
        assert_ne!(
            delay_task_name("OneDrive", "run-user:OneDrive"),
            delay_task_name("OneDrive", "folder-user:OneDrive.lnk")
        );
        assert_eq!(fnv1a(""), 0x811c_9dc5);
        assert_eq!(fnv1a("a"), 0xe40c_292c);
    }

    #[test]
    fn logon_tasks_only() {
        let daily = r#"<Task><Triggers><CalendarTrigger/></Triggers><Actions><Exec><Command>a.exe</Command></Exec></Actions></Task>"#;
        assert_eq!(read_logon_task(daily), None);
        let com =
            r#"<Task><Triggers><LogonTrigger/></Triggers><Actions><ComHandler/></Actions></Task>"#;
        assert_eq!(read_logon_task(com).as_deref(), Some(""));
    }

    #[test]
    fn store_name_lookups() {
        let full = "Microsoft.Todos_2.1.0.0_x64__8wekyb3d8bbwe";
        assert_eq!(
            resource_candidates("ms-resource:app_name_ms_todo", full, "Microsoft.Todos"),
            vec![
                "@{Microsoft.Todos_2.1.0.0_x64__8wekyb3d8bbwe?ms-resource://Microsoft.Todos/Resources/app_name_ms_todo}",
                "@{Microsoft.Todos_2.1.0.0_x64__8wekyb3d8bbwe?ms-resource://Microsoft.Todos/app_name_ms_todo}",
            ]
        );
        assert_eq!(
            resource_candidates("ms-resource://X.Y/Res/AppName", full, "X.Y"),
            vec!["@{Microsoft.Todos_2.1.0.0_x64__8wekyb3d8bbwe?ms-resource://X.Y/Res/AppName}"]
        );
        assert_eq!(
            resource_candidates("Plain Name", full, "X"),
            Vec::<String>::new()
        );
        assert_eq!(
            task_display_name("OneDrive Startup Task-S-1-5-21-3039545539-1001"),
            "OneDrive Startup Task"
        );
        assert_eq!(task_display_name("VendorTask"), "VendorTask");
    }

    #[test]
    fn durations() {
        assert_eq!(duration_seconds("PT60S"), Some(60));
        assert_eq!(duration_seconds("PT1M30S"), Some(90));
        assert_eq!(duration_seconds("PT2H"), Some(7200));
        assert_eq!(duration_seconds("PT"), Some(0));
        assert_eq!(duration_seconds("P1D"), None);
        assert_eq!(duration_seconds("PT5"), None);
    }
}
