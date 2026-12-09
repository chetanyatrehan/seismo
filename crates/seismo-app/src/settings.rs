//! The user's choices, kept in a small text file in their profile:
//! `%APPDATA%\Seismo\settings.ini`. One `key = value` per line; unknown keys and bad
//! values are ignored, so an old or hand-edited file never stops Seismo from starting.
//!
//! "Start with Windows" is not stored here: the entry in the `Run` key is the setting,
//! so turning it off in Task Manager or elsewhere is respected.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    /// Follow the Windows app theme.
    #[default]
    System,
    Light,
    Dark,
}

/// How long Rewind can keep history, in hours: 24 hours, 3 days or 7 days.
pub const RETENTION_CHOICES: [u32; 3] = [24, 72, 168];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Show the CPU, memory and GPU graphs above the table.
    pub show_graphs: bool,
    pub theme: ThemeChoice,
    /// Record history for Rewind.
    pub record_history: bool,
    /// How long history is kept, in hours: one of [`RETENTION_CHOICES`].
    pub retention_hours: u32,
    /// Closing the window keeps Seismo recording in the notification area.
    pub keep_in_tray: bool,
    /// The one-time note that Seismo is still running in the tray has been shown.
    pub tray_note_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_graphs: true,
            theme: ThemeChoice::System,
            record_history: true,
            retention_hours: 24,
            keep_in_tray: true,
            tray_note_shown: false,
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match (key.trim(), value.trim()) {
                ("show_graphs", v) => s.show_graphs = bool_or(v, s.show_graphs),
                ("theme", "system") => s.theme = ThemeChoice::System,
                ("theme", "light") => s.theme = ThemeChoice::Light,
                ("theme", "dark") => s.theme = ThemeChoice::Dark,
                ("record_history", v) => s.record_history = bool_or(v, s.record_history),
                ("keep_in_tray", v) => s.keep_in_tray = bool_or(v, s.keep_in_tray),
                ("tray_note_shown", v) => s.tray_note_shown = bool_or(v, s.tray_note_shown),
                ("retention_hours", v) => {
                    if let Some(h) = v.parse().ok().filter(|h| RETENTION_CHOICES.contains(h)) {
                        s.retention_hours = h;
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let theme = match self.theme {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        };
        [
            "# Seismo settings".to_string(),
            format!("show_graphs = {}", self.show_graphs),
            format!("theme = {theme}"),
            format!("record_history = {}", self.record_history),
            format!("retention_hours = {}", self.retention_hours),
            format!("keep_in_tray = {}", self.keep_in_tray),
            format!("tray_note_shown = {}", self.tray_note_shown),
            String::new(),
        ]
        .join("\n")
    }

    fn path() -> Option<PathBuf> {
        std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("Seismo").join("settings.ini"))
    }

    /// Reads the file, or the defaults if there is none.
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map_or_else(Self::default, |t| Self::parse(&t))
    }

    /// Writes the file. A failure (for example a read-only profile) only means the choice
    /// is not remembered next time.
    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.to_text());
    }
}

fn bool_or(value: &str, default: bool) -> bool {
    match value {
        "true" => true,
        "false" => false,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        let s = Settings {
            show_graphs: false,
            theme: ThemeChoice::Dark,
            record_history: false,
            retention_hours: 168,
            keep_in_tray: false,
            tray_note_shown: true,
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(
            Settings::parse(&Settings::default().to_text()),
            Settings::default()
        );
    }

    #[test]
    fn unknown_or_broken_lines_keep_the_defaults() {
        let s = Settings::parse(
            "theme = purple\nshow_graphs = maybe\nnot a setting\nwidth = 3\n\
             retention_hours = 5\nretention_hours = lots\nkeep_in_tray = no",
        );
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn files_from_before_history_get_the_history_defaults() {
        let s = Settings::parse("# Seismo settings\nshow_graphs = false\ntheme = system\n");
        assert!(!s.show_graphs);
        assert!(s.record_history);
        assert_eq!(s.retention_hours, 24);
        assert!(s.keep_in_tray);
        assert!(!s.tray_note_shown);
    }

    #[test]
    fn spaces_around_values_are_allowed() {
        let s = Settings::parse("  show_graphs=false  \n theme =light");
        assert!(!s.show_graphs);
        assert_eq!(s.theme, ThemeChoice::Light);
    }
}
