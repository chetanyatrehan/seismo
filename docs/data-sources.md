# Data sources

This page lists where each number in Seismo comes from, and which data needs admin rights. Seismo runs as a normal user and never asks for admin rights. When something needs admin, Seismo says what it is; you can choose to run Seismo as administrator yourself.

## How these were checked

The "Without admin" column is measured, not guessed. On 2026-12-04, read-only probes called each API as a normal user (medium integrity, not elevated) on Windows 11, with a a mid-range CPU, an a laptop GPU and 300 running processes. Nothing on the system was changed. Rows marked "documented" were not probed, and the docs are the source.

## What Seismo shows

Since M1, Seismo shows **CPU, memory and GPU** only. Disk and network were built during M1 and then removed: the totals for the whole PC worked, but disk and network per app need ETW, and ETW needs admin rights (see below). An admin mode was tried and dropped too, to keep Seismo simple and always non-elevated. The disk, network and ETW rows below stay as a record of what was checked.

## Processes and system totals

| Data | Source | Without admin | Notes |
| --- | --- | --- | --- |
| Process list: name, PID, parent PID, threads, handles | `NtQuerySystemInformation(SystemProcessInformation)` | **Yes, all 300 processes** | One call returns every process. It is the cheapest way to sample, and it works even for processes that cannot be opened. |
| CPU per process | Same call: kernel and user time. CPU % is the change between two samples, divided by the time between them and the number of logical CPUs. | **Yes, all processes** | |
| Memory per process | Same call: working set, private bytes, commit | **Yes, all processes** | |
| I/O bytes per process | Same call: read, write and other transfer counts | **Yes, all processes** (188 of 302 had written bytes) | This counts all I/O, including network and device I/O, not only disk. Read with the rest of the process data, but not shown. |
| Exe path, command line | `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, then `QueryFullProcessImageNameW` and `NtQueryInformationProcess(ProcessCommandLineInformation)` | **Partly: 158 of 299 processes** | The rest belong to SYSTEM, other users or protected processes. As admin, almost all open. Without a path, Seismo groups by image name. |
| App name and icon | File version info of the exe (`GetFileVersionInfoW`), and the package name for Store apps | Where the path is known | Lets Seismo show "Google Chrome" instead of `chrome.exe`. |
| Total CPU | `GetSystemTimes` | Yes (documented) | |
| Total memory, commit, cache | `GlobalMemoryStatusEx`, `GetPerformanceInfo` | Yes (documented) | |
| Disk active time and throughput | PDH `PhysicalDisk(*)\% Idle Time` and `Disk Bytes/sec` | Yes (documented) | Active time = 100% minus idle time, the same idea as Task Manager's "Active time". Not used since M1. |
| Network totals | `GetIfTable2` (bytes per network adapter) | Yes (documented) | Not used since M1. Reading these counters needs no internet connection; Seismo still makes no network connections. |
| GPU per process | PDH `GPU Engine(*)\Utilization Percentage` and `GPU Process Memory(*)\Dedicated Usage` | **Yes** (480 engine instances, 51 process memory instances) | The instance names contain the PID. A process's GPU use is its busiest engine, like Task Manager. Opening the PDH query takes about 300 ms, so the GPU counters are read on a background thread every second and never slow down start-up. Idle CPU with GPU sampling on is about 0.1%. |
| CPU speed and limit | `CallNtPowerInformation(ProcessorInformation)` | **Yes** (max 3301 MHz, current 1908, limit 3301) | A limit below the max hints at thermal or power throttling. The "current" value is not exact on modern CPUs, so Seismo only uses it as a hint, together with PDH `Processor Information(*)\% Processor Performance`. |

## Data that needs admin

| Data | Source | Without admin | What Seismo does |
| --- | --- | --- | --- |
| Exact disk and network bytes per process | ETW (Event Tracing for Windows): the kernel file, disk and network providers | **No: "Access is denied"** when starting a trace session | Not used. An ETW session for exact per-app disk and network numbers worked as admin in an M1 trial (network numbers matched), but disk and network were removed from Seismo (see "What Seismo shows"). Members of the "Performance Log Users" group can also start sessions (documented). |
| Boot and sign-in durations, apps that slowed startup | Event log `Microsoft-Windows-Diagnostics-Performance/Operational`: event 100 (boot), events 101 to 110 (what slowed it) | **No: "unauthorized operation"** | Without admin, Seismo shows boot and sign-in times from the System log (next table). After one elevated run, it saves the parsed boot history locally, so it stays visible without admin. |
| Paths and command lines of SYSTEM and protected processes | `OpenProcess` | No (141 of 299 refused) | Name, CPU and memory still come from `NtQuerySystemInformation`. |
| Starting and stopping most services | Service Control Manager | **Depends on the service.** The service's own security settings decide. | Seismo reads each service's permissions and shows Start or Stop only when they will work; otherwise it shows "Needs admin". Example: a normal user may start Windows Update (`wuauserv`) but not stop it, and may do neither for the Print Spooler. |
| Startup entries for all users | `HKLM\...\Run`, the all-users Startup folder | Readable, **not writable** (checked: Users have no write right on `HKLM\...\Run`) | Entries for the current user (`HKCU`) can be changed without admin. All-users entries show "Needs admin". |

## Boot and sign-in without admin

| Data | Source | Without admin |
| --- | --- | --- |
| When Windows started, and the boot type | System log, `Microsoft-Windows-Kernel-Boot` event 27 and `Microsoft-Windows-Kernel-General` event 12 | **Yes** |
| Firmware and boot manager time | System log, `Kernel-Boot` event 30 (`ExitBootServicesExit`, ms) | **Yes** |
| Ready for sign-in, and signing in | `Winlogon/Operational` events 811 and 1 | **Yes** |
| Taskbar ready | `Shell-Core/Operational` event 9649 (`ImmersiveShellAndTaskbar`) | **Yes** |
| Each startup app's launch | `Shell-Core/Operational` events 9707/9708 and 62408/62409 | **Yes** |

Used since M3; see [decision 0003](decisions/0003-startup.md). The Shell-Core log keeps only a few days, so Seismo saves what it reads.

**Fast Startup:** with Fast Startup on (the default), "Shut down" is a partial hibernation. On the probe PC, the last full start was on 2026-12-03 20:52, but the last boot event was 2026-12-04 10:58: that was a Fast Startup resume. Kernel-Boot event 27 records the boot type: `0x0` is a cold boot and `0x1` is a Fast Startup boot (the probe PC had both). Seismo shows the type next to each boot, because the durations are not comparable.

## Developer tools and startup entries

| Data | Source | Without admin |
| --- | --- | --- |
| Listening ports and their owner process | `GetExtendedTcpTable(TCP_TABLE_OWNER_PID_LISTENER)`, `GetExtendedUdpTable(UDP_TABLE_OWNER_PID)`, IPv4 and IPv6 | **Yes** (21 TCP listeners, 18 with an owner PID other than System) |
| Services, their state and their process | `EnumServicesStatusExW` | **Yes** (297 services, 125 running with a PID) |
| Which services run inside each `svchost.exe` | Same call: the PID of each running service | **Yes** (85 `svchost` processes, at most 5 services in one) |
| Startup entries: Run keys | `HKCU` and `HKLM` `\Software\Microsoft\Windows\CurrentVersion\Run` | Yes, to read (8 user and 4 all-users entries) |
| Enabled or disabled state | `...\Explorer\StartupApproved\Run`, the same values Task Manager uses | Yes for the current user |
| Startup folders | Shell known folders `Startup` and `CommonStartup` | Yes |
| Logon scheduled tasks | Task Scheduler COM API | **Yes, to read** (212 tasks, 32 with a logon trigger) |
| Ending a process, changing its priority | `TerminateProcess`, `SetPriorityClass` | For the user's own processes (documented). "Realtime" priority needs admin. |

**Delaying a startup entry** has no built-in Windows setting. Since M3, Seismo turns the entry off and adds a per-user task in Task Scheduler (folder `\Seismo`) that starts it 60 seconds after sign-in; a normal user may do both (probed with a placeholder task). Undo turns the entry on and removes the task.

## What Seismo writes

| What | Where | Notes |
| --- | --- | --- |
| Settings | `%APPDATA%\Seismo\settings.ini` | One `key = value` per line. |
| History | `%LOCALAPPDATA%\Seismo\History` | Local, not roaming. Format and retention: [decision 0002](decisions/0002-history-store.md). |
| Start with Windows | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `Seismo` | Only while the setting is on. No admin rights needed. |
| Starts of Windows | `%LOCALAPPDATA%\Seismo\boots.txt` | The last 100 starts, as read from the event logs. |
| Startup entries turned off or on | `...\Explorer\StartupApproved\Run`, `Run32`, `StartupFolder`; a Store app's startup task `State` | Only when the user changes an entry; the same values Task Manager writes. |
| Delayed startup entries | Task Scheduler folder `\Seismo`, one task per entry | Only when the user delays an entry; removed by Undo delay. |

## Sampling plan

- Every second: one `NtQuerySystemInformation` call for all processes (about 2 ms for 285 processes), plus the system totals. Measured in M1: Seismo idles at about 0.1% CPU, under the 0.5% budget.
- Every second, on a background thread: the GPU counters.
- Every 10 seconds: the list of services. Paths and app names are looked up once per new process.
- After the first frame: app icons, at most 24 per update, so start-up is not held up.
- Every second: one history sample with the totals and the busiest apps (about 330 bytes). The history is opened after the first frame.
- While the window is hidden, Seismo samples and records but builds no rows and draws nothing.
- On demand: command lines, file version info, ports, services, startup entries and event logs.
- Process handles, app names and icons are cached per process and dropped when the process exits.
