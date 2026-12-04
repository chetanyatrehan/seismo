# Data sources

This page lists where each number in Seismo comes from, and which data needs admin rights. Seismo runs as a normal user. When something needs admin, Seismo says what it is and offers to restart elevated; it never asks for admin just to start.

## How these were checked

The "Without admin" column is measured, not guessed. On 2026-12-04, read-only probes called each API as a normal user (medium integrity, not elevated) on Windows 11, with a a mid-range CPU, an a laptop GPU and 300 running processes. Nothing on the system was changed. Rows marked "documented" were not probed, and the docs are the source.

## Processes and system totals

| Data | Source | Without admin | Notes |
| --- | --- | --- | --- |
| Process list: name, PID, parent PID, threads, handles | `NtQuerySystemInformation(SystemProcessInformation)` | **Yes, all 300 processes** | One call returns every process. It is the cheapest way to sample, and it works even for processes that cannot be opened. |
| CPU per process | Same call: kernel and user time. CPU % is the change between two samples, divided by the time between them and the number of logical CPUs. | **Yes, all processes** | |
| Memory per process | Same call: working set, private bytes, commit | **Yes, all processes** | |
| I/O bytes per process | Same call: read, write and other transfer counts | **Yes, all processes** (188 of 302 had written bytes) | This counts all I/O, including network and device I/O, not only disk. Seismo labels it "I/O" unless ETW is running. |
| Exe path, command line | `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, then `QueryFullProcessImageNameW` and `NtQueryInformationProcess(ProcessCommandLineInformation)` | **Partly: 158 of 299 processes** | The rest belong to SYSTEM, other users or protected processes. As admin, almost all open. Without a path, Seismo groups by image name. |
| App name and icon | File version info of the exe (`GetFileVersionInfoW`), and the package name for Store apps | Where the path is known | Lets Seismo show "Google Chrome" instead of `chrome.exe`. |
| Total CPU | `GetSystemTimes` | Yes (documented) | |
| Total memory, commit, cache | `GlobalMemoryStatusEx`, `GetPerformanceInfo` | Yes (documented) | |
| Disk active time and throughput | PDH `PhysicalDisk(*)\% Idle Time` and `Disk Bytes/sec` | Yes (documented) | Active time = 100% minus idle time, the same idea as Task Manager's "Active time". |
| Network totals | `GetIfTable2` (bytes per network adapter) | Yes (documented) | |
| GPU per process | PDH `GPU Engine(*)\Utilization Percentage` and `GPU Process Memory(*)\Dedicated Usage` | **Yes** (480 engine instances, 51 process memory instances) | The instance names contain the PID. Reading 480 instances every second may cost too much CPU; M1 measures this and may sample GPU less often. |
| CPU speed and limit | `CallNtPowerInformation(ProcessorInformation)` | **Yes** (max 3301 MHz, current 1908, limit 3301) | A limit below the max hints at thermal or power throttling. The "current" value is not exact on modern CPUs, so Seismo only uses it as a hint, together with PDH `Processor Information(*)\% Processor Performance`. |

## Data that needs admin

| Data | Source | Without admin | What Seismo does |
| --- | --- | --- | --- |
| Exact disk and network bytes per process | ETW (Event Tracing for Windows): the kernel file, disk and network providers | **No: "Access is denied"** when starting a trace session | Without admin, Seismo shows I/O bytes per process and network totals for the whole PC. As admin, it starts an ETW session for exact per-process disk and network numbers. Members of the "Performance Log Users" group can also start sessions (documented). |
| Boot and sign-in durations, apps that slowed startup | Event log `Microsoft-Windows-Diagnostics-Performance/Operational`: event 100 (boot), events 101 to 110 (what slowed it) | **No: "unauthorized operation"** | Without admin, Seismo shows boot and sign-in times from the System log (next table). After one elevated run, it saves the parsed boot history locally, so it stays visible without admin. |
| Paths and command lines of SYSTEM and protected processes | `OpenProcess` | No (141 of 299 refused) | Name, CPU and memory still come from `NtQuerySystemInformation`. |
| Starting and stopping most services | Service Control Manager | **Depends on the service.** The service's own security settings decide. | Seismo reads each service's permissions and shows Start or Stop only when they will work; otherwise it shows "Needs admin". Example: a normal user may start Windows Update (`wuauserv`) but not stop it, and may do neither for the Print Spooler. |
| Startup entries for all users | `HKLM\...\Run`, the all-users Startup folder | Readable, **not writable** (checked: Users have no write right on `HKLM\...\Run`) | Entries for the current user (`HKCU`) can be changed without admin. All-users entries show "Needs admin". |

## Boot and sign-in without admin

| Data | Source | Without admin |
| --- | --- | --- |
| When Windows started, and the boot type | System log, `Microsoft-Windows-Kernel-Boot` event 27 and `Microsoft-Windows-Kernel-General` event 12 | **Yes** |
| When the user signed in | System log, `Microsoft-Windows-Winlogon` event 7001 | **Yes** |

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

**Delaying a startup entry** has no built-in Windows setting. M3 will test two options: turning the entry off and launching it from a per-user scheduled task with a delay, or launching it from Seismo after sign-in. Both must be easy to undo.

## Sampling plan

- Every second: one `NtQuerySystemInformation` call for all processes, plus the system totals. Its cost is measured in M1 against the idle CPU budget (under 0.5%).
- Every few seconds, or only when visible: GPU counters and anything that needs a handle per process.
- On demand: command lines, file version info, ports, services, startup entries and event logs.
- Process handles, app names and icons are cached per process and dropped when the process exits.
