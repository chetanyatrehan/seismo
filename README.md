# Seismo

An open-source task manager for Windows that opens instantly, uses very little memory, and can tell you what slowed your PC down, even after it happened.

> **Status: early development.** The live view, Rewind and the Startup page work (milestones M1 to M3). There is nothing to download yet. Progress is tracked in [ROADMAP.md](ROADMAP.md).

## What it does

- **Live view.** Processes grouped by app, so all of Chrome is one row and each `svchost` shows its service names. Apps, background processes and Windows processes in separate sections, like Task Manager, with real app icons. CPU, memory and GPU for each app and for the whole PC, with live graphs. End task, end process tree, priority, open file location, copy name, PID, path or command line, and a details pane. Resizable columns, light and dark themes, and a settings page.
- **Rewind.** A recorded chart of CPU, memory and GPU for the last 24 hours (3 or 7 days in Settings). Click, drag or use the arrow keys to go back to any moment and see which apps were using the PC then. Spikes (90% or more for 30 seconds) are marked as events with the app behind them, and [ and ] jump between them. The last hour keeps every second; older history keeps a summary per minute, so 24 hours take about 3 MB.
- **Keeps recording in the background.** Closing the window leaves Seismo in the notification area, where it records without drawing anything (about 8 MB of memory). "Start with Windows" in Settings starts it there at sign-in, so the history has no gaps.
- **Startup.** How long each start of the PC took, from the Windows event log and without admin rights: firmware, Windows up to the sign-in screen, sign-in to the desktop, and every startup app with how long Windows took to start it, on a timeline. The time spent typing a PIN is shown but never counted. Each start is compared with the usual time of starts of the same kind (a cold boot and a Fast Startup are not comparable). Every startup entry (Run keys, Startup folders, Store apps, tasks at sign-in) can be turned off or on the way Task Manager does it, or started 60 seconds after sign-in, and every change can be undone.
- **Safe by default.** Protected system processes cannot be ended by accident, and Seismo checks that a process is still the same one before ending it, because Windows reuses process IDs. Seismo runs without admin rights.

## What it will do

- **"Why is my PC slow?"** Plain-language answers from fixed rules, for example "Windows Update has been using 40% of your CPU for 10 minutes". No AI and no internet.
- **Developer tools.** See which process is listening on a port, end it in one click, and start or stop services.
- **Keyboard first.** Press / to filter, arrow keys to move, Del to end a task (all work now), and Ctrl+K for the command palette (planned).

## Performance budget

Measured at the end of M2 with `scripts/bench.ps1` on a release build, with history recording on: the median of 10 starts, then a minute idle.

| Metric | Target | M2 result |
| --- | --- | --- |
| First frame drawn | under 200 ms | **140 ms** |
| Memory with history recording | under 30 MB | **15 MB** private working set with the window open; **8 MB** in the notification area |
| CPU while idle, sampling every second | under 0.5% | **0.09%** of all CPUs with the window open (live view or Rewind); **0.05%** in the notification area |
| History on disk | small and capped | About 1.2 MB per hour of one-second detail, kept for 2 hours, and about 0.5 MB per day of minute summaries; never more than 64 MB |
| Exe size | | 11.1 MB, one file |

"First frame drawn" is when Seismo's window has its first full frame with real data. The window is fully on screen at about 300 ms, because Windows 11 plays a 100 to 150 ms opening animation for every app; an empty window measured the same way takes about 220 ms.

Hardware: a mid-range Windows 11 laptop with a normal set of apps running. Measured on 2026-12-09, plugged in. M1 measured 137 ms and 14 MB on the same PC.

M3 (the Startup page) adds nothing to start-up or idle use: the page reads its data on a background thread only when it is opened, in about 0.5 s. Measured side by side with the M2 build on the same PC (on battery, where Windows slows the CPU to about half speed), both took about 300 ms to the first frame and used 15 MB.

## Privacy

Seismo makes no network connections. There is no telemetry, no update check and no account. Settings and history stay on your PC. The history holds CPU, memory and GPU numbers and the names and paths of the busiest apps, nothing else: no window titles, command lines or file names. It is in `%LOCALAPPDATA%\Seismo\History`; Settings can turn recording off or delete it. This is enforced in the code: the build rejects network types and crates (see [SECURITY.md](SECURITY.md)).

## How it compares

| App | What it does well | What Seismo adds |
| --- | --- | --- |
| Windows Task Manager | Built in | History, a real startup timeline instead of High, Medium and Low, plain-language answers |
| AppControl | Free, 72-hour history, app alerts | Open source, startup management, service control |
| System Informer | Open source and very deep | A calm interface for people who are not experts, history |
| Process Explorer | Detailed process tree from Microsoft | History, startup timeline, plain-language answers |

History on its own is not new. Seismo's aim is the combination: open source, light and instant, history, a startup timeline, plain answers and developer tools.

## Requirements

Windows 10 or 11, 64-bit.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
