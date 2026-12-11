# Changelog

All notable changes to Seismo are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

Nothing yet.

## 1.0.0 - 2026-12-11

The first stable release. Seismo is an open-source task manager for Windows that keeps recording, so you can go back to the moment your PC slowed down and see which app did it. It opens in about 140 ms, uses about 15 MB of memory, needs no admin rights and never connects to the internet.

### Highlights

- **Live view.** Apps grouped the way you think of them, with CPU, memory and GPU, safe End task, priority, file location and details.
- **Rewind.** Go back to any second of the last 24 hours (or 3 or 7 days) and see which apps were busy; spikes are marked with the app behind them.
- **Startup.** How long each start of Windows took and which startup apps slowed it, from the event log without admin rights; turn entries off or start them a minute later, and undo any change.
- **"Why is my PC slow?"** A plain answer from fixed rules, naming the apps involved. No AI and no internet.
- **Alerts**, off by default, the **command palette** (Ctrl+K), contrast themes, display scaling and screen reader support.
- A per-user **installer** and a **portable zip**, with SHA-256 checksums and, from this release on, a build attestation for each file.

### Added since 0.1.0

- The website, [seismoapp.vercel.app](https://seismoapp.vercel.app): a tour of every part of Seismo, downloads with checksums, the performance budget and a manual. Its source is in `site/`, and CI checks its pages and links.
- A README with a banner, a preview and build instructions, a roadmap, a code of conduct and an up-to-date security policy.

### Security

- A program that uses the name of a critical Windows process, such as `csrss.exe`, and hides its path can no longer pass for Windows: Seismo reads long paths, and a process a normal user can open to end is treated like any other app.
- The Startup page lists every task in Seismo's own Task Scheduler folder that is not one of its delays, lists Startup folder files with unusual names, and reads all task folders.
- A damaged or edited `boots.txt` can no longer crash the Startup page or stop it reading new starts.
- Paths handed to File Explorer are checked first; app names from exe files are kept short; ending a very deep process tree cannot overflow the stack; only your own startup entries can be delayed.
- Releases run the dependency checks before publishing, sign their files in a job that runs no build code, and get NSIS fresh from its checked download.

## 0.1.0 - 2026-12-10

The first pre-release: everything planned for 1.0.0 is in it. Before 1.0.0 come the website, the repository going public and code signing.

### Added

**Live view**

- Processes grouped by app, in Apps, Background processes and Windows processes sections, like Task Manager, with app icons and process counts. Each `svchost` shows its service names.
- CPU, memory and GPU for each app and for the whole PC, with live graphs and heat colours behind busy numbers.
- End task and end process tree, with confirmation. Protected system processes cannot be ended by accident, and Seismo checks that a process ID was not reused before ending it.
- A right-click menu: priority, open file location, copy name, PID, path or command line, and a details pane.
- Filter by name, service or PID; sortable columns whose widths are remembered.

**Rewind**

- A recorded chart of CPU, memory and GPU for the last hour, 6 hours, 24 hours, 3 days or 7 days. Go back to any moment with the mouse or the arrow keys and see which apps were using the PC then.
- Spikes of 90% or more lasting 30 seconds are marked as events with the app behind each; [ and ] jump between them. Gaps show where nothing was recorded.
- Seismo keeps recording in the notification area when its window is closed, and "Start with Windows" starts it there at sign-in.
- Its own history store: one-second detail for the last hours, minute summaries for 24 hours (or 3 or 7 days), a checksum on every record, and never more than 64 MB.

**Startup**

- Each start of Windows from the Windows event log, without admin rights: firmware, Windows up to the sign-in screen, sign-in to the desktop, and every startup app on a timeline, compared with the usual time of starts of the same kind.
- Every startup entry (Run keys, Startup folders, Store apps, tasks at sign-in) can be turned off or on the way Task Manager does it, or started 60 seconds after sign-in. Every change can be undone.

**"Why is my PC slow?" and alerts**

- A plain answer from eight fixed rules over the last 10 minutes: the CPU busy and who uses it, one app holding the CPU, memory or commit nearly full, browsers with many processes, the CPU slowed down, a busy GPU, Windows' own background work, and a fresh start. Each answer names the apps involved, lists what was checked, and links the spikes Rewind recorded. No AI and no internet.
- Alerts, off by default: an app using a lot of CPU, memory nearly full, a busy GPU or a slowed CPU, with thresholds to choose and at most one notification per cause every 30 minutes.

**Everywhere**

- The command palette: Ctrl+K from any page to go to a page, show or end an app, open a Rewind span or spike, change a setting, refresh the startup list, delete history or quit.
- Light (paper) and dark (graphite) looks that can follow Windows, and Settings saved in `%APPDATA%\Seismo\settings.ini`.
- Accessibility: Windows contrast themes, animation effects turned off, display scale up to 200%, keyboard focus on every control, and names for screen readers. See [accessibility](docs/accessibility.md).
- An About section in Settings with the version, the licenses and About Slint.

**Install**

- `Seismo-0.1.0-x64-setup.exe`: a per-user installer that needs no admin rights. An update closes a running Seismo first so its history is written. The uninstaller offers to undo delayed startup apps and asks before deleting history and settings.
- `Seismo-0.1.0-x64-portable.zip`: Seismo without installing.
- Both include `THIRD-PARTY-NOTICES.txt`, and the release lists their SHA-256 checksums. They are not code-signed yet.
