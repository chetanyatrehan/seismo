# Roadmap

Seismo is built in seven milestones. The first public release is 1.0.0, at the end of M6.

| Milestone | What it delivers | Status |
| --- | --- | --- |
| M0 | Repository setup and CI, native UI prototypes with benchmark numbers and a license check, the UI toolkit decision, the data-source plan, and a static design mockup | Done: [Slint chosen](docs/decisions/0001-ui-toolkit.md), [data sources](docs/data-sources.md), [mockup](design/mockup/index.html) |
| M1 | Live view: processes grouped by app, core metrics, end task, filter, protected-process rules, and tests for the collector | Done: CPU, memory and GPU; [measured numbers](README.md#performance-budget) |
| M2 | Rewind: the history store with retention, the timeline, and automatic events | Done: [history store](docs/decisions/0002-history-store.md), recording from the notification area |
| M3 | Startup timeline from the event log, and startup entry management | Done: [startup design](docs/decisions/0003-startup.md), no admin rights needed |
| M4 | "Why is my PC slow?" rules and alerts | Done: [rules and alerts](docs/decisions/0004-why-slow-and-alerts.md), no admin rights needed |
| M5 | The command palette (developer tools dropped) | Done: [command palette](docs/decisions/0005-command-palette.md) |
| M6 | Design polish, accessibility pass, performance budget met and documented, installer and portable release, website, then 1.0.0 | In progress: 0.1.0 pre-release with the [installer, zip and release workflow](docs/decisions/0006-release.md), [accessibility](docs/accessibility.md), [code signing options](docs/code-signing.md), and the [website](site/README.md), built and not deployed yet. Left: deploying the website, making the repository public, and 1.0.0 |

## Changes to the plan

- **Disk and network were removed in M1.** They were built, then taken out: disk and network per app need ETW, which needs admin rights, and an admin mode made Seismo harder to use. Seismo shows CPU, memory and GPU, and never asks for admin rights. See [data sources](docs/data-sources.md#what-seismo-shows).

- **Rewind records from the notification area.** History needs Seismo to be running, so M2 added the tray icon, "Start with Windows" and a single running copy, which were not in the first plan.

- **No developer tools.** The Ports and Services pages planned for M5 were dropped: Task Manager already starts and stops services, and listening ports are a developer's question. M5 is the command palette only. See [decision 0005](docs/decisions/0005-command-palette.md).

## Not planned

- Network features of any kind, including telemetry, update checks and cloud sync.
- A kernel driver. Seismo uses documented Windows APIs only.
- AI features. Answers come from fixed rules that can be read and tested.
