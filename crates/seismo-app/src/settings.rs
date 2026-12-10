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
/// The choices on the Alerts page.
pub const ALERT_CPU_PERCENTS: [u32; 3] = [10, 25, 50];
pub const ALERT_CPU_MINUTES: [u32; 3] = [2, 5, 10];
pub const ALERT_MEMORY_PERCENTS: [u32; 3] = [85, 90, 95];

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
    /// Alerts: off by default. The thresholds are one of the choices above.
    pub alerts_on: bool,
    pub alert_cpu: bool,
    pub alert_cpu_percent: u32,
    pub alert_cpu_minutes: u32,
    pub alert_memory: bool,
    pub alert_memory_percent: u32,
    pub alert_gpu: bool,
    pub alert_slowed: bool,
    /// The live view's CPU, memory and GPU column widths, in logical pixels, as the user
    /// last dragged them; between [`COLUMN_MIN`] and [`COLUMN_MAX`].
    pub cpu_width: u32,
    pub memory_width: u32,
    pub gpu_width: u32,
}

/// The narrowest and widest a column can be dragged (the same as in table.slint).
pub const COLUMN_MIN: u32 = 56;
pub const COLUMN_MAX: u32 = 260;

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_graphs: true,
            theme: ThemeChoice::System,
            record_history: true,
            retention_hours: 24,
            keep_in_tray: true,
            tray_note_shown: false,
            alerts_on: false,
            alert_cpu: true,
            alert_cpu_percent: 25,
            alert_cpu_minutes: 5,
            alert_memory: true,
            alert_memory_percent: 90,
            alert_gpu: true,
            alert_slowed: true,
            cpu_width: 84,
            memory_width: 100,
            gpu_width: 72,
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
                ("alerts_on", v) => s.alerts_on = bool_or(v, s.alerts_on),
                ("alert_cpu", v) => s.alert_cpu = bool_or(v, s.alert_cpu),
                ("alert_memory", v) => s.alert_memory = bool_or(v, s.alert_memory),
                ("alert_gpu", v) => s.alert_gpu = bool_or(v, s.alert_gpu),
                ("alert_slowed", v) => s.alert_slowed = bool_or(v, s.alert_slowed),
                ("alert_cpu_percent", v) => {
                    s.alert_cpu_percent = choice(v, &ALERT_CPU_PERCENTS, s.alert_cpu_percent);
                }
                ("alert_cpu_minutes", v) => {
                    s.alert_cpu_minutes = choice(v, &ALERT_CPU_MINUTES, s.alert_cpu_minutes);
                }
                ("alert_memory_percent", v) => {
                    s.alert_memory_percent =
                        choice(v, &ALERT_MEMORY_PERCENTS, s.alert_memory_percent);
                }
                ("cpu_width", v) => s.cpu_width = width_or(v, s.cpu_width),
                ("memory_width", v) => s.memory_width = width_or(v, s.memory_width),
                ("gpu_width", v) => s.gpu_width = width_or(v, s.gpu_width),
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
            format!("alerts_on = {}", self.alerts_on),
            format!("alert_cpu = {}", self.alert_cpu),
            format!("alert_cpu_percent = {}", self.alert_cpu_percent),
            format!("alert_cpu_minutes = {}", self.alert_cpu_minutes),
            format!("alert_memory = {}", self.alert_memory),
            format!("alert_memory_percent = {}", self.alert_memory_percent),
            format!("alert_gpu = {}", self.alert_gpu),
            format!("alert_slowed = {}", self.alert_slowed),
            format!("cpu_width = {}", self.cpu_width),
            format!("memory_width = {}", self.memory_width),
            format!("gpu_width = {}", self.gpu_width),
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

/// One of `choices`, or `default` if the value is not one of them.
fn choice(value: &str, choices: &[u32], default: u32) -> u32 {
    value
        .parse()
        .ok()
        .filter(|v| choices.contains(v))
        .unwrap_or(default)
}

/// A column width, held between the narrowest and widest a column can be.
fn width_or(value: &str, default: u32) -> u32 {
    value
        .parse::<u32>()
        .map_or(default, |w| w.clamp(COLUMN_MIN, COLUMN_MAX))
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
            alerts_on: true,
            alert_cpu: false,
            alert_cpu_percent: 50,
            alert_cpu_minutes: 10,
            alert_memory: false,
            alert_memory_percent: 95,
            alert_gpu: false,
            alert_slowed: false,
            cpu_width: 120,
            memory_width: 56,
            gpu_width: 260,
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(
            Settings::parse(&Settings::default().to_text()),
            Settings::default()
        );
    }

    #[test]
    fn column_widths_stay_in_range() {
        let s = Settings::parse(
            "cpu_width = 10
memory_width = 9999
gpu_width = wide",
        );
        assert_eq!(s.cpu_width, COLUMN_MIN);
        assert_eq!(s.memory_width, COLUMN_MAX);
        assert_eq!(s.gpu_width, Settings::default().gpu_width);
    }

    #[test]
    fn unknown_or_broken_lines_keep_the_defaults() {
        let s = Settings::parse(
            "theme = purple\nshow_graphs = maybe\nnot a setting\nwidth = 3\n\
             retention_hours = 5\nretention_hours = lots\nkeep_in_tray = no\n\
             alert_cpu_percent = 33\nalert_cpu_minutes = x\nalert_memory_percent = 100",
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
        assert!(!s.alerts_on, "alerts are off by default");
        assert_eq!(
            (
                s.alert_cpu_percent,
                s.alert_cpu_minutes,
                s.alert_memory_percent
            ),
            (25, 5, 90)
        );
    }

    #[test]
    fn spaces_around_values_are_allowed() {
        let s = Settings::parse("  show_graphs=false  \n theme =light");
        assert!(!s.show_graphs);
        assert_eq!(s.theme, ThemeChoice::Light);
    }
}
