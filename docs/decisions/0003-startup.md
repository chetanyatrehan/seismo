# 0003: Startup timeline and startup entries

**Status:** accepted
**Date:** 2026-12-09

## The question

The Startup page should answer two questions: how long did the PC take to start, and which apps made it slower? Then it should let the user turn startup apps off, or start them a minute later. All of it without admin rights, because Seismo never asks for them ([0002](0002-history-store.md), and the user's choice in M1).

## Where the numbers come from

Windows writes every start to its event logs. Seismo only reads them; it never changes how the PC starts, except for the startup entries the user changes. Probed as a normal user on 2026-12-09:

| Phase | Source | Readable without admin |
| --- | --- | --- |
| Firmware (UEFI) and boot manager | System log, `Kernel-Boot` event 30: milliseconds from reset until Windows takes over (`ExitBootServicesExit`) | Yes |
| Boot type | System log, `Kernel-Boot` event 27: `BootType` 0 = cold boot, 1 = Fast Startup, 2 = resume from hibernation | Yes |
| Windows starts | System log, `Kernel-General` event 12: the time the kernel started | Yes |
| Ready for sign-in | `Winlogon/Operational` event 811: the first sign-in notification after the start | Yes |
| The user signs in | `Winlogon/Operational` event 1, "Authentication started" | Yes |
| Taskbar ready | `Shell-Core/Operational` event 9649 for `ImmersiveShellAndTaskbar` | Yes |
| Each startup app | `Shell-Core/Operational` events 9707 and 9708 (Run keys), 62408 and 62409 (other startup items): when Windows began and finished starting each one | Yes |
| Windows' own boot score and "apps that slowed boot" | `Diagnostics-Performance/Operational` events 100 to 110 | **No.** Not used: Seismo stays without admin |

On the probe PC: firmware 4.1 s, Windows 24.2 s to the sign-in screen, 7.5 s waiting at the sign-in screen, 3.9 s from sign-in to the taskbar, then the startup apps, the slowest being 18.6 s.

The page shows:

- **Boot:** firmware plus Windows, from power-on to the sign-in screen.
- **Sign-in to desktop:** from signing in to the taskbar.
- **Startup apps:** from the first startup app to the last one Windows started.
- The time spent at the sign-in screen is shown but never counted: it is the user typing a PIN, not the PC being slow.
- Each start is compared with the median of the last 10 starts of the same type, because a Fast Startup and a cold boot are not comparable.

Phases whose events are missing (for example, an automatic sign-in, or a log that was cleared) show as "not recorded" instead of a guess.

**Matching launches to entries.** Shell-Core logs the end of each command line, from the exe name on (for example `OneDrive.exe" /background`). It is matched against the end of each entry's command, so apps that all start through an `Update.exe` (Chat app, Team chat, Teams) each get their own time. Only Run keys and Startup folders are started this way: tasks and Store apps get no time.

**Keeping the history of starts.** The Shell-Core log is small and keeps only a few days. Seismo saves what it reads in `%LOCALAPPDATA%\Seismo\boots.txt`, so older starts keep their per-app detail. It keeps the last 100 starts.

## Startup entries

| Source | Read | Turn on or off | Delay |
| --- | --- | --- | --- |
| `Run` key, current user (`HKCU`) | Yes | Yes | Yes |
| `Run` key, all users (`HKLM`, and `WOW6432Node` for 32-bit apps) | Yes | Needs admin | Needs admin |
| Startup folder, current user | Yes | Yes | Yes |
| Startup folder, all users | Yes | Needs admin | Needs admin |
| Store apps with a startup task | Yes | Yes | No (Windows starts them itself) |
| Scheduled tasks that run at sign-in, except Windows' own (`\Microsoft\Windows\`) | Yes | Only tasks the user may change; others say "Needs admin" | No |

**Turning on and off** works the way Task Manager and Windows Settings do it, so all three always agree:

- Run keys and Startup folders: the entry stays, and a 12-byte value under `Explorer\StartupApproved` (`Run`, `Run32` or `StartupFolder`) marks it on (first byte even, 2) or off (first byte odd, 3, followed by the time it was turned off).
- Store apps: the `State` value of the app's startup task (1 = off by the user, 2 = on).
- Scheduled tasks: the task's own Enabled flag.

Nothing is ever deleted, so every change can be undone.

## Delaying an app

Windows has no setting to start an app a little after sign-in. Seismo does it with a scheduled task, the user's choice on 2026-12-09:

1. Seismo turns the entry off (as above).
2. It registers a task in the folder `\Seismo` of Task Scheduler, named `Delayed startup - <entry> (<code>)`, for the current user only, with a sign-in trigger and a 60-second delay, running the entry's own command at normal priority. No admin rights are needed (probed with a placeholder task).
   - The code in the name comes from the entry's ID, so a Run value and a shortcut with the same name never share a task.
   - A Startup folder shortcut is started by Explorer opening the shortcut, so its arguments and "Start in" folder apply, and shortcuts whose target cannot be read (Store apps, installer shortcuts) still start.
   - If turning the entry off fails, the task is removed again, so the app never starts twice.
3. **Undo delay** deletes the task and turns the entry back on.

The task works without Seismo: if Seismo is closed or uninstalled, the app still starts after a minute. Each task's description says what it is and that it can be removed in Seismo or in Task Scheduler. If the entry is turned on again elsewhere while the task exists, the app would start twice; Seismo shows that and offers to undo the delay.

## How this was tested

Every test that changes something works on placeholders only, never on the user's real startup entries or apps:

- Registry tests use keys of their own (`HKCU\Software\SeismoTest...`) and delete them.
- Task Scheduler tests use a folder of their own and a placeholder task that runs `cmd.exe /c exit`, and delete both.
- Reading the real event logs and the real startup list is read-only.

## Consequences

- Reading the event logs takes some time, so the Startup page reads them on a background thread the first time it opens, and Seismo saves what it found.
- The numbers are what Windows logged. If Windows stops logging an event in a future version, that phase shows "not recorded".
