# Roadmap

Seismo was planned in seven milestones, M0 to M6, and all of them are done: 1.0.0 is the first stable release. This page lists what comes next, what changed from the first plan, and what is not planned.

## Next

| Step | Status |
| --- | --- |
| Feedback from the first users of 1.0.0, and the fixes it leads to | Open: [report a problem](https://github.com/chetanyatrehan/seismo/issues) |
| Apply to [SignPath Foundation](https://signpath.org) for free code signing (see [code signing](docs/code-signing.md)) | Planned |

## Later

- A [winget](https://learn.microsoft.com/windows/package-manager/) package, so `winget install Seismo` works.
- More rules for "Why is my PC slow?", from real cases that users report.
- Translations, if people ask for them.

## Milestones

| Milestone | What it delivered | Status |
| --- | --- | --- |
| M0 | Repository setup and CI, native UI prototypes with benchmark numbers and a license check, the UI toolkit decision, the data-source plan, and a static design mockup | Done: [Slint chosen](docs/decisions/0001-ui-toolkit.md), [data sources](docs/data-sources.md), [mockup](design/mockup/index.html) |
| M1 | The live view: processes grouped by app, core metrics, end task, filter, protected-process rules, and tests for the collector | Done: CPU, memory and GPU |
| M2 | Rewind: the history store with retention, the timeline, and automatic events | Done: [history store](docs/decisions/0002-history-store.md), recording from the notification area |
| M3 | The startup timeline from the event log, and startup entry management | Done: [startup design](docs/decisions/0003-startup.md), no admin rights needed |
| M4 | "Why is my PC slow?" rules and alerts | Done: [rules and alerts](docs/decisions/0004-why-slow-and-alerts.md), no admin rights needed |
| M5 | The command palette | Done: [command palette](docs/decisions/0005-command-palette.md) |
| M6 | Design polish, accessibility, the performance budget met and documented, the installer and portable release, the website, then 1.0.0 | Done: 0.1.0 pre-release and 1.0.0, [installer, zip and release workflow](docs/decisions/0006-release.md), [accessibility](docs/accessibility.md), [performance](README.md#performance), the [website](https://seismoapp.vercel.app) ([source](site/README.md)), the repository public with GitHub's security features on |

## Changes to the plan

- **Disk and network were removed in M1.** They were built, then taken out: disk and network per app need ETW, which needs admin rights, and an admin mode made Seismo harder to use. Seismo shows CPU, memory and GPU, and never asks for admin rights. See [data sources](docs/data-sources.md#what-seismo-shows).
- **Rewind records from the notification area.** History needs Seismo to be running, so M2 added the tray icon, "Start with Windows" and a single running copy, which were not in the first plan.
- **No developer tools.** The Ports and Services pages planned for M5 were dropped: Task Manager already starts and stops services, and listening ports are a developer's question. See [decision 0005](docs/decisions/0005-command-palette.md).
- **A pre-release before 1.0.0.** 0.1.0 was published while the repository was still private, so the release process could be tried end to end before the first public release.

## Not planned

- Network features of any kind, including telemetry, update checks and cloud sync.
- A kernel driver. Seismo uses documented Windows APIs only.
- AI features. Answers come from fixed rules that can be read and tested.
- Admin features, such as per-app disk and network use or starting and stopping services.
