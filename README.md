# Seismo

An open-source task manager for Windows that opens instantly, uses very little memory, and can tell you what slowed your PC down, even after it happened.

> **Status: early development.** There is nothing to download yet. Progress is tracked in [ROADMAP.md](ROADMAP.md).

## What it will do

- **Live view.** Processes grouped by app, so all of Chrome is one row and each `svchost` shows its service names. CPU, memory, disk, network and GPU, with end task, end process tree, priority, command line and the parent tree.
- **Rewind.** A timeline of the last 24 hours. Scrub back to any moment and see which apps used CPU, memory and disk at that time. Spikes are marked as events you can jump to.
- **Startup timeline.** Real boot and sign-in durations from the Windows event log, which apps made startup slower, and every startup entry with enable, disable and delay.
- **"Why is my PC slow?"** Plain-language answers from fixed rules, for example "Windows Update is using the disk at 100%". No AI and no internet.
- **Developer tools.** See which process is listening on a port, end it in one click, and start or stop services.
- **Keyboard first.** Type to filter, Ctrl+K for the command palette, Del to end a task.
- **Safe by default.** Protected system processes cannot be ended by accident. Seismo runs without admin rights and asks to restart as admin only for the data that needs it.

## Performance budget

These are targets, not results yet. Each one will be measured with `scripts/bench.ps1` and published here with the hardware it ran on.

| Metric | Target |
| --- | --- |
| First window on a cold start | under 200 ms |
| Memory with history recording | under 30 MB |
| CPU while idle, sampling every second | under 0.5% |
| History on disk | small and capped |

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
