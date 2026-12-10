# Changelog

All notable changes to Seismo are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

Nothing has been released yet.

### Added

- A per-user installer and a portable zip (M6), built by `scripts/package.ps1` and by a release workflow that creates a draft release from a version tag. The installer needs no admin rights, closes a running Seismo so its history is written, and its uninstaller offers to undo delayed startup apps and to keep the history. Both come with `THIRD-PARTY-NOTICES.txt` and SHA-256 checksums.
- `seismo.exe` has its icon, version information and an application manifest (M6).
- Settings has an About section with the version, the licenses and About Slint (M6).
- Accessibility (M6): Windows contrast themes, animation effects off, a live change of the Windows app theme, keyboard focus for every choice, clearer screen reader text, and a first window that fits the screen at any display scale.
- The live view's column widths are remembered (M6).
- The command palette (M5): Ctrl+K from any page to go to a page, show or end an app, open a Rewind span or spike, switch the look, the graphs or the alerts, refresh the startup list, delete history or quit, with matching that finds letters in order.
- "Why is my PC slow?" (M4): eight fixed rules over the last 10 minutes (CPU busy, an app holding the CPU, memory or commit nearly full, browsers with many processes, the CPU slowed down, a busy GPU, Windows' own background work, a fresh start), each with the apps involved, what was checked, and the spikes Rewind recorded.
- Alerts (M4): off by default; an app using a lot of CPU, memory nearly full, a busy GPU, or a slowed CPU, with thresholds to choose, quiet for 30 minutes per cause, and a click opens the answer.
- The Startup page (M3): each start of Windows from the event log (firmware, Windows, sign-in, each startup app) on a timeline, compared with the usual time of starts of the same kind, without admin rights. Starts are kept in `%LOCALAPPDATA%\Seismo\boots.txt`.
- Startup entries from Run keys, Startup folders, Store apps and tasks at sign-in: turn them off or on the way Task Manager does, or start them 60 seconds after sign-in with a per-user task in Task Scheduler (folder `\Seismo`); every change can be undone.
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

### Removed

- The empty Ports and Services pages, which were never built: Task Manager already starts and stops services.
