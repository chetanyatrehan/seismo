# Changelog

All notable changes to Seismo are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

Nothing has been released yet.

### Added

- Rewind (M2): a drum chart of CPU, memory and GPU for the last hour, 6 hours, 24 hours, 3 days or 7 days, with the apps at any moment, gaps where nothing was recorded, and events for spikes of 90% or more lasting 30 seconds, with the app behind each.
- A history store of Seismo's own: one-second detail for the last hours, minute summaries for the retention period (24 hours by default), checksums on every record, and a 64 MB cap.
- Seismo keeps recording in the notification area when its window is closed, can start there with Windows, and runs as a single copy.
- Settings: Record history, Keep history for, Keep recording when the window is closed, Start with Windows, and Delete history.
- Seismo's own icon in the title bar, the taskbar and the notification area.
- Live view (M1): processes grouped by app, in Apps, Background processes and Windows processes sections, with app icons and process counts.
- CPU, memory and GPU for each app and for the whole PC, with live graphs and heat colours.
- End task and end process tree, with protected system processes and a check that a process ID was not reused.
- Right-click menu: priority, open file location, copy name, PID, path or command line, and a details pane.
- Filter by name, service or PID; keyboard control; resizable, sortable columns.
- Light and dark themes, and a settings page saved in `%APPDATA%\Seismo\settings.ini`.
