# Seismo

An open-source task manager for Windows that opens instantly, uses very little memory, and can tell you what slowed your PC down, even after it happened.

**Website:** [seismoapp.vercel.app](https://seismoapp.vercel.app)

> **Status: pre-release.** 0.1.0 is the first release: the live view, Rewind, the Startup page, "Why is my PC slow?", alerts and the command palette all work. Before 1.0.0 come the repository going public and code signing. Progress is tracked in [ROADMAP.md](ROADMAP.md); changes are in [CHANGELOG.md](CHANGELOG.md).

## What it does

- **Live view.** Processes grouped by app, so all of Chrome is one row and each `svchost` shows its service names. Apps, background processes and Windows processes in separate sections, like Task Manager, with real app icons. CPU, memory and GPU for each app and for the whole PC, with live graphs. End task, end process tree, priority, open file location, copy name, PID, path or command line, and a details pane. Resizable columns, light and dark themes, and a settings page.
- **Rewind.** A recorded chart of CPU, memory and GPU for the last 24 hours (3 or 7 days in Settings). Click, drag or use the arrow keys to go back to any moment and see which apps were using the PC then. Spikes (90% or more for 30 seconds) are marked as events with the app behind them, and [ and ] jump between them. The last hour keeps every second; older history keeps a summary per minute, so 24 hours take about 3 MB.
- **Keeps recording in the background.** Closing the window leaves Seismo in the notification area, where it records without drawing anything (about 8 MB of memory). "Start with Windows" in Settings starts it there at sign-in, so the history has no gaps.
- **Startup.** How long each start of the PC took, from the Windows event log and without admin rights: firmware, Windows up to the sign-in screen, sign-in to the desktop, and every startup app with how long Windows took to start it, on a timeline. The time spent typing a PIN is shown but never counted. Each start is compared with the usual time of starts of the same kind (a cold boot and a Fast Startup are not comparable). Every startup entry (Run keys, Startup folders, Store apps, tasks at sign-in) can be turned off or on the way Task Manager does it, or started 60 seconds after sign-in, and every change can be undone.
- **"Why is my PC slow?"** A plain answer from fixed rules, checked every second: the CPU busy and who uses it, one app holding the CPU for minutes, memory nearly full and who holds it, browsers with many processes, the CPU slowed down on battery or when hot, a busy GPU, and Windows' own work (Windows Update, Defender, Search) named as such. Each answer names the apps involved with a button to show them in the live view, lists what was checked, and links the spikes Rewind recorded. No AI and no internet.
- **Alerts.** A quiet Windows notification when an app uses a lot of CPU for a while, memory is nearly full, the GPU stays busy or the CPU is slowed down. Off by default, with thresholds to choose, at most once every 30 minutes per cause, and silent during Do not disturb.
- **Keyboard first.** Ctrl+K opens the command palette from any page: type a few letters to go to a page, show or end an app, jump to a spike in Rewind, or change a setting. Press / to filter the live view, the arrow keys to move, Enter for details and Del to end the selected app.
- **Accessible.** Follows Windows' contrast themes, animation settings, light or dark app theme and display scale up to 200%. Every control works with the keyboard and has a name for screen readers. See [accessibility](docs/accessibility.md).
- **Safe by default.** Protected system processes cannot be ended by accident, and Seismo checks that a process is still the same one before ending it, because Windows reuses process IDs. Seismo runs without admin rights.

## Install

Download the latest release from [GitHub Releases](https://github.com/chetanyatrehan/seismo/releases). Each release has two files, for Windows 10 and 11 (64-bit):

- **`Seismo-<version>-x64-setup.exe`** installs Seismo for you only, without admin rights, with a Start menu shortcut. Remove it from Settings, Apps; the uninstaller asks whether to keep your history.
- **`Seismo-<version>-x64-portable.zip`** needs no install: unzip it anywhere and open `seismo.exe`.

Each release lists the SHA-256 checksum of both files. Seismo is not code-signed yet, so Windows may show "Windows protected your PC" the first time: click **More info**, then **Run anyway**. See [code signing](docs/code-signing.md) and [how releases are built](docs/decisions/0006-release.md).

## Performance budget

Measured for 0.1.0 with `scripts/bench.ps1` on the release build, with history recording and the "Why is my PC slow?" rules running: the median of 10 starts, then a minute idle.

| Metric | Target | 0.1.0 result |
| --- | --- | --- |
| First frame drawn | under 200 ms | **143 ms** |
| Memory with history recording | under 30 MB | **15 MB** private working set with the window open; **8.5 MB** in the notification area |
| CPU while idle, sampling every second | under 0.5% | **0.14%** of all CPUs with the window open; **0.06%** in the notification area |
| History on disk | small and capped | About 1.2 MB per hour of one-second detail, kept for 2 hours, and about 0.5 MB per day of minute summaries; never more than 64 MB |
| Download | | 5.2 MB installer, 6.3 MB portable zip; `seismo.exe` is 12.7 MB, one file |

"First frame drawn" is when Seismo's window has its first full frame with real data. Windows 11 also plays a short opening animation for every app, so the window is fully on screen a little later.

Measured on a mid-range Windows 11 laptop, plugged in, with a normal set of apps running. The Startup page reads its data on a background thread only when it is opened, so it adds nothing to start-up time or idle use. The rules behind "Why is my PC slow?" run every second and take well under a millisecond.

## Privacy

Seismo makes no network connections. There is no telemetry, no update check and no account. Settings and history stay on your PC. The history holds CPU, memory and GPU numbers and the names and paths of the busiest apps, nothing else: no window titles, command lines or file names. It is in `%LOCALAPPDATA%\Seismo\History`; Settings can turn recording off or delete it. This is enforced in the code: the build rejects network types and crates (see [SECURITY.md](SECURITY.md)).

## How it compares

| App | What it does well | What Seismo adds |
| --- | --- | --- |
| Windows Task Manager | Built in | History, a real startup timeline instead of High, Medium and Low, plain-language answers |
| AppControl | Free, 72-hour history, app alerts | Open source, a startup timeline and startup management, plain-language answers |
| System Informer | Open source and very deep | A calm interface for people who are not experts, history |
| Process Explorer | Detailed process tree from Microsoft | History, startup timeline, plain-language answers |

History on its own is not new. Seismo's aim is the combination: open source, light and instant, history, a startup timeline, plain answers and quiet alerts. It leaves out what Task Manager already does well, such as starting and stopping services.

## Requirements

Windows 10 or 11, 64-bit.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
