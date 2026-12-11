<p align="center">
  <img src="docs/assets/banner.svg" alt="Seismo: a task manager for Windows that remembers what slowed your PC down" width="100%">
</p>

<p align="center">
  <a href="https://github.com/chetanyatrehan/seismo/actions/workflows/ci.yml"><img src="https://github.com/chetanyatrehan/seismo/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/chetanyatrehan/seismo/releases"><img src="https://img.shields.io/github/v/release/chetanyatrehan/seismo?include_prereleases&label=release&color=b0172d" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-24231f" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-24231f" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/built%20with-Rust-24231f" alt="Built with Rust">
</p>

<p align="center">
  <a href="https://seismoapp.vercel.app"><b>Website</b></a> ·
  <a href="https://seismoapp.vercel.app/download/">Download</a> ·
  <a href="https://seismoapp.vercel.app/tour/">Tour</a> ·
  <a href="https://seismoapp.vercel.app/manual/">Manual</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="ROADMAP.md">Roadmap</a>
</p>

Seismo is an open-source task manager for Windows that keeps recording. Like Task Manager it shows what is using your PC right now; unlike it, Seismo remembers. When your PC slows down, it leaves a mark, and you can go back to that moment to see which app did it. It opens in about 140 ms, uses about 15 MB of memory, needs no admin rights and never connects to the internet.

<p align="center">
  <img src="docs/assets/preview.png" alt="Drawings of Seismo's live view, Rewind, Startup page and 'Why is my PC slow?' answer, with made-up apps and numbers" width="100%">
  <br>
  <sub>Seismo's main views, as drawn on the website with made-up apps and numbers.</sub>
</p>

> [!NOTE]
> **Seismo 1.0.0 is out.** [Download it](https://github.com/chetanyatrehan/seismo/releases/latest) for Windows 10 or 11. Changes are listed in [CHANGELOG.md](CHANGELOG.md); what comes next is in [ROADMAP.md](ROADMAP.md).

## Features

**Live view.** Processes grouped by app, so all of a browser is one row and each `svchost` shows the services it runs. Apps, background processes and Windows processes in separate sections, with real app icons, CPU, memory and GPU for every app and for the whole PC, and live graphs. End a task or a whole process tree, change priority, open the file location, copy the name, PID, path or command line.

**Rewind.** A recording of CPU, memory and GPU for the last 24 hours (3 or 7 days if you choose). Drag through it, or use the arrow keys, to see which apps were busy at any moment. Spikes of 90% or more for 30 seconds become events with the app behind them. Seismo keeps recording from the notification area when its window is closed, and can start there with Windows.

**Startup.** How long each start of Windows took, from the Windows event log and without admin rights: firmware, Windows, sign-in and every startup app, on a timeline, compared with your usual starts. Turn any startup entry off or on the way Task Manager does, or start it a minute after sign-in. Every change can be undone.

**"Why is my PC slow?"** A plain answer in a sentence, from eight fixed rules over the last 10 minutes: the CPU busy and who uses it, one app holding the CPU, memory nearly full, browsers with many processes, a slowed CPU, a busy GPU, Windows' own background work, a fresh start. Each answer names the apps involved and lists what was checked. No AI and no internet.

**Alerts.** Off by default. When turned on, a quiet Windows notification when an app uses a lot of CPU for a while, memory is nearly full, the GPU stays busy or the CPU is slowed down, at most once every 30 minutes per cause.

**Keyboard and accessibility.** <kbd>Ctrl</kbd>+<kbd>K</kbd> opens a command palette for every page, app and setting. Seismo follows Windows' contrast themes, animation settings, light or dark theme and display scale up to 200%, and every control has a name for screen readers. See [accessibility](docs/accessibility.md).

**Safe by default.** Protected system processes cannot be ended by accident, ending anything asks first, and Seismo checks that a process is still the one you chose, because Windows reuses process IDs.

## Install

Download the latest release from the [website](https://seismoapp.vercel.app/download/) or [GitHub Releases](https://github.com/chetanyatrehan/seismo/releases). Windows 10 or 11, 64-bit.

| File | What it is |
| --- | --- |
| `Seismo-<version>-x64-setup.exe` | Installs Seismo for your user only, without admin rights, with a Start menu shortcut. Remove it from Settings, Apps; the uninstaller asks whether to keep your history. |
| `Seismo-<version>-x64-portable.zip` | No install: unzip it anywhere and open `seismo.exe`. |

Seismo is not code-signed yet, so Windows may say "Windows protected your PC" the first time: click **More info**, then **Run anyway**. Each release lists the SHA-256 checksum of both files; check a download in PowerShell with `Get-FileHash .\Seismo-<version>-x64-setup.exe`. Each file also has a build attestation: `gh attestation verify .\Seismo-<version>-x64-setup.exe --repo chetanyatrehan/seismo` shows the workflow run and commit it was built from. See [how releases are built](docs/decisions/0006-release.md) and [code signing](docs/code-signing.md).

## Keyboard

| Keys | What they do |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | Command palette: pages, apps, Rewind spans and spikes, settings |
| <kbd>1</kbd> to <kbd>4</kbd> | Live, Rewind, Startup, Why slow? |
| <kbd>/</kbd> | Filter the live view by name, service or PID |
| <kbd>Enter</kbd>, <kbd>Del</kbd> | Details of the selected app, end it (Seismo asks first) |
| <kbd>←</kbd> <kbd>→</kbd>, <kbd>[</kbd> <kbd>]</kbd> | Move through Rewind, jump between spikes |

All keys are in the [manual](https://seismoapp.vercel.app/manual/#keys).

## Performance

Seismo has a budget, because a recorder is only useful if it is running when the slowdown happens. Measured for 1.0.0 with [`scripts/bench.ps1`](scripts/bench.ps1) on the release build, with history recording and the "Why is my PC slow?" rules running: the median of 10 starts, then a minute idle, on a mid-range Windows 11 laptop.

| Reading | Budget | 1.0.0 |
| --- | --- | --- |
| First frame drawn | under 200 ms | **135 ms** |
| Memory while recording | under 30 MB | **15 MB** with the window open, **8.4 MB** in the notification area |
| CPU while idle, sampling every second | under 0.5% | **0.15%** with the window open, **0.07%** in the notification area |
| History on disk | small and capped | about 3 MB a day, never more than 64 MB |
| Download | | 5.2 MB installer, 6.5 MB portable zip |

Seismo is written in Rust with a native interface ([Slint](https://slint.dev), drawn in software); there is no web browser inside it. More on the [performance page](https://seismoapp.vercel.app/performance/).

## Privacy and security

- **No network.** Seismo makes no network connections: no telemetry, no update check, no account, no crash reports. The build rejects network code ([`clippy.toml`](clippy.toml), [`deny.toml`](deny.toml)).
- **Your data stays local.** Settings are in `%APPDATA%\Seismo`, history in `%LOCALAPPDATA%\Seismo\History`. The history holds CPU, memory and GPU numbers and the names and paths of the busiest apps; no window titles, command lines or file contents. Settings can turn recording off or delete it.
- **No admin rights.** Seismo runs as you and never asks Windows for more.
- **Careful dependencies.** Every crate is pinned, at least 14 days old, checked against the RustSec advisory database and limited to MIT-compatible licenses in CI.

To report a vulnerability, see [SECURITY.md](SECURITY.md).

## How it compares

| App | What it does well | What Seismo adds |
| --- | --- | --- |
| Windows Task Manager | Built in | History, a real startup timeline instead of High, Medium and Low, plain-language answers |
| AppControl | Free, 72-hour history, app alerts | Open source, a startup timeline and startup management, plain-language answers |
| System Informer | Open source and very deep | A calm interface for people who are not experts, history |
| Process Explorer | Detailed process tree from Microsoft | History, a startup timeline, plain-language answers |

History on its own is not new. Seismo's aim is the combination: open source, light and instant, history, a startup timeline, plain answers and quiet alerts. It leaves out what Task Manager already does well, such as starting and stopping services, and shows CPU, memory and GPU only, because per-app disk and network use need admin rights ([why](docs/data-sources.md#what-seismo-shows)).

## Build from source

You need Windows 10 or 11, [rustup](https://rustup.rs) and the Visual Studio C++ build tools with the Windows SDK. The Rust version is pinned in [`rust-toolchain.toml`](rust-toolchain.toml) and installed automatically.

```powershell
git clone https://github.com/chetanyatrehan/seismo
cd seismo
cargo run -p seismo-app --release
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the tests, the checks CI runs, how to build the installer and the zip, and the rules for changes.

## Documentation

| Document | What it covers |
| --- | --- |
| [Website manual](https://seismoapp.vercel.app/manual/) | Keys, where data is kept, startup changes, removing Seismo, questions |
| [docs/data-sources.md](docs/data-sources.md) | Where each number comes from, and what needs admin rights |
| [docs/accessibility.md](docs/accessibility.md) | The Windows settings Seismo follows, and how it was checked |
| [docs/decisions/](docs/decisions/) | Design decisions: UI toolkit, history store, startup, rules and alerts, command palette, releases |
| [docs/code-signing.md](docs/code-signing.md) | Code signing options |
| [ROADMAP.md](ROADMAP.md) | Milestones and what comes next |

## Credits

Seismo's interface is built with [Slint](https://slint.dev) under its Royalty-free License; Settings, About shows the About Slint panel. The line icons come from [iconfx](https://github.com/chetanyatrehan/iconfx). The licenses of everything inside `seismo.exe` are in `THIRD-PARTY-NOTICES.txt` in every download.

## License

Seismo is released under the [MIT License](LICENSE).
