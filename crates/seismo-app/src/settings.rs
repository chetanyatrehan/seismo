//! The user's choices, kept in a small text file in their profile:
//! `%APPDATA%\Seismo\settings.ini`. One `key = value` per line; unknown keys and bad
//! values are ignored, so an old or hand-edited file never stops Seismo from starting.

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeChoice {
    /// Follow the Windows app theme.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Show the CPU, memory, disk, network and GPU graphs above the table.
    pub show_graphs: bool,
    pub theme: ThemeChoice,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_graphs: true,
            theme: ThemeChoice::System,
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
                ("show_graphs", "true") => s.show_graphs = true,
                ("show_graphs", "false") => s.show_graphs = false,
                ("theme", "system") => s.theme = ThemeChoice::System,
                ("theme", "light") => s.theme = ThemeChoice::Light,
                ("theme", "dark") => s.theme = ThemeChoice::Dark,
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
        format!(
            "# Seismo settings\nshow_graphs = {}\ntheme = {theme}\n",
            self.show_graphs
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        let s = Settings {
            show_graphs: false,
            theme: ThemeChoice::Dark,
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn unknown_or_broken_lines_keep_the_defaults() {
        let s = Settings::parse("theme = purple\nshow_graphs = maybe\nnot a setting\nwidth = 3");
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn spaces_around_values_are_allowed() {
        let s = Settings::parse("  show_graphs=false  \n theme =light");
        assert!(!s.show_graphs);
        assert_eq!(s.theme, ThemeChoice::Light);
    }
}
