# Seismo

An open-source task manager for Windows that opens instantly, uses very little memory, and can tell you what slowed your PC down, even after it happened.

> **Status: early development.** The live view works (milestone M1). There is nothing to download yet. Progress is tracked in [ROADMAP.md](ROADMAP.md).

## What it does

- **Live view.** Processes grouped by app, so all of Chrome is one row and each `svchost` shows its service names. Apps, background processes and Windows processes in separate sections, like Task Manager, with real app icons. CPU, memory and GPU for each app and for the whole PC, with live graphs. End task, end process tree, priority, open file location, copy name, PID, path or command line, and a details pane. Resizable columns, light and dark themes, and a settings page.
- **Safe by default.** Protected system processes cannot be ended by accident, and Seismo checks that a process is still the same one before ending it, because Windows reuses process IDs. Seismo runs without admin rights.

## What it will do

- **Rewind.** A timeline of the last 24 hours. Scrub back to any moment and see which apps used CPU, memory and GPU at that time. Spikes are marked as events you can jump to.
- **Startup timeline.** Real boot and sign-in durations from the Windows event log, which apps made startup slower, and every startup entry with enable, disable and delay.
- **"Why is my PC slow?"** Plain-language answers from fixed rules, for example "Windows Update has been using 40% of your CPU for 10 minutes". No AI and no internet.
- **Developer tools.** See which process is listening on a port, end it in one click, and start or stop services.
- **Keyboard first.** Press / to filter, arrow keys to move, Del to end a task (all work now), and Ctrl+K for the command palette (planned).

## Performance budget

Measured at the end of M1 with `scripts/bench.ps1` on a release build: the median of 10 starts, then 30 seconds idle.

| Metric | Target | M1 result |
| --- | --- | --- |
| First frame drawn | under 200 ms | **137 ms** |
| Memory | under 30 MB, with history recording | **14 MB** private working set (live view only; history comes in M2) |
| CPU while idle, sampling every second | under 0.5% | **0.1%** of all CPUs |
| History on disk | small and capped | Comes in M2 |
| Exe size | | 10.4 MB, one file |

"First frame drawn" is when Seismo's window has its first full frame with real data. The window is fully on screen at about 300 ms, because Windows 11 plays a 100 to 150 ms opening animation for every app; an empty window measured the same way takes about 220 ms.

Hardware: a mid-range Windows 11 laptop with a normal set of apps running. Measured on 2026-12-09.

## Privacy

Seismo makes no network connections. There is no telemetry, no update check and no account. Settings and history stay on your PC. This is enforced in the code: the build rejects network types and crates (see [SECURITY.md](SECURITY.md)).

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
