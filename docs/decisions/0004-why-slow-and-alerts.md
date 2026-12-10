# 0004: "Why is my PC slow?" and alerts

**Status:** accepted
**Date:** 2026-12-10

## The question

When the PC feels slow, the user should get a plain answer in one place: what is slowing it down right now, who is responsible, and whether it will pass on its own. And when an app keeps a resource busy for a long time, Seismo may say so with a quiet notification, if the user wants that. No AI, no internet and no admin rights: every answer comes from a fixed rule that can be read and tested.

## How it works

The `seismo-diagnose` crate keeps the last 10 minutes of samples in memory (one per second: the totals, the busiest apps, the apps it watches by name, the CPU speed and the power source) and runs its rules over them. It needs no history file, so it works with "Record history" off too. It has no Windows calls and no I/O, so every rule is tested with made-up samples.

Each rule gives a **finding** when it applies: how serious it is, a one-sentence title, an explanation, the apps involved, and what the user can do. Every rule also gives a **check** line, so the page shows what was looked at even when everything is fine.

## The rules

| Rule | Applies when | What it says |
| --- | --- | --- |
| CPU busy | The whole CPU averaged 80% or more over the last 30 seconds | How busy, and the three apps using the most |
| An app holds the CPU | One app averaged 20% or more of the whole CPU over the last 5 minutes | The app, how much, for how long |
| Memory nearly full | Memory in use is 85% or more (serious at 92%), or committed memory is 90% or more of the limit | How full, and the three apps holding the most |
| Many browser processes | A browser runs 30 or more processes, or holds 25% or more of the memory | The browser, its processes and memory, and that each tab and extension is a process |
| CPU slowed down | The CPU ran at under 70% of its normal speed for the last 30 seconds while busy (40% or more) | On battery or battery saver: Windows saves power. Plugged in: heat or the power plan may be holding it back |
| GPU busy | The GPU averaged 90% or more over the last minute | The app using it (usually a game, which is expected) |
| Windows is busy with itself | A known Windows background task averaged 10% or more CPU over the last minute | Windows Update installing, Microsoft Defender scanning, Windows Search indexing, or compatibility checks, and that it finishes on its own |
| Windows just restarted | Windows restarted less than 3 minutes ago | Startup apps are still loading; see the Startup page |

**One cause, one finding.** An app that the "CPU busy" finding already names gets no second card for holding the CPU; a commit limit near full is told on the memory card; and a browser is only "worth knowing" when the memory card already names what holds memory. So the answer counts causes, not rules.

**Restarts and Fast Startup.** With Fast Startup on (the Windows default), "Shut down" does not restart Windows, so "Windows just restarted" and the uptime check count from the last real restart, and are labelled that way.

**Power source unknown.** If Windows cannot say whether the PC runs on battery, the slowed-CPU finding names saving power and heat as possible causes instead of guessing. Energy saver (Windows 11) can be on while plugged in; that case has its own wording.

Windows background tasks are recognised by their exe names (for example `TiWorker.exe` for the Windows Modules Installer, `MsMpEng.exe` for Defender, `SearchIndexer.exe` for Search). Browsers too (`chrome.exe`, `msedge.exe`, `firefox.exe`, `brave.exe`, `opera.exe`, `vivaldi.exe`).

**CPU speed.** The performance counter `\Processor Information(_Total)\% Processor Performance` gives the speed as a share of the CPU's normal (base) speed: over 100% with turbo, well under 100% when Windows or the firmware slows it down. `GetSystemPowerStatus` says whether the PC runs on battery and whether battery saver is on. Both work without admin. The CPU temperature (`MSAcpi_ThermalZoneTemperature`) needs admin, so Seismo does not read it and never claims heat as a fact, only as a possible cause.

**Not covered.** Disk and network are not measured since M1, so rules about them (for example "the disk is at 100%") are not possible.

## The page

- The answer first: "Nothing is slowing your PC down right now", or how many things are, most serious first.
- One card per finding, with its apps and a button that shows the app in the live view, where it can be ended.
- "What Seismo checked": every rule's check line with its current value.
- "Earlier": the spike events Rewind recorded in the last 24 hours, with a button to open Rewind at each.

## Alerts

Off by default, as the brief asks. When turned on, Seismo shows a Windows notification from its notification-area icon:

| Alert | Default | Can be set to |
| --- | --- | --- |
| An app uses a lot of CPU | 25% of the CPU for 5 minutes | 10%, 25% or 50%; for 2, 5 or 10 minutes |
| Memory nearly full | 90% | 85%, 90% or 95% |
| GPU busy | 90% for 5 minutes | on or off |
| CPU slowed down | on | on or off |

- Each alert is shown at most once every 30 minutes for the same app or cause (the GPU counts as one cause, whichever app uses it), so it stays quiet.
- An alert only counts as shown when the notification icon is there to show it; otherwise it is not used up.
- The rules' samples use a clock that never goes back, so changing or correcting the time does not restart the window or the quiet periods.
- Notifications respect Windows' Do not disturb (quiet time).
- Clicking an alert opens the "Why is my PC slow?" page (clicking Seismo's other notification only opens the window).
- Alerts need Seismo running; with alerts on, its icon stays in the notification area so it can show them.
- The Alerts page lists the alerts shown since Seismo started.

## Consequences

- Seismo keeps about 10 minutes of samples in memory for the rules: at most about 1 MB.
- The rules run once per second and take well under a millisecond.
- The rules and their thresholds are fixed in code and listed here; changing one changes this record.
