# 0002: History store for Rewind

**Status:** accepted
**Date:** 2026-12-09

## The question

Rewind shows what used the CPU, memory and GPU at any moment of the last 24 hours. Seismo has to record a sample every second, keep the history small and capped, survive crashes and power cuts, and answer "what was happening at 09:42:13?" quickly, all within the budget of under 30 MB of memory and under 0.5% idle CPU.

## Decision

A small file format of Seismo's own in the `seismo-history` crate, with no new dependencies and no unsafe code.

SQLite was considered. It is robust, but it would add a large C library to every build, compile C code in CI, and bring many features Seismo does not need. The data here is simple: one sample per second, always appended in time order, read back by time, and deleted whole hours or days at a time. Append-only files with a checksum on every record cover that with a few hundred lines of tested Rust.

## What is recorded

Every second, while Seismo runs:

- **The whole PC:** CPU %, memory in use, total memory and GPU %.
- **The busiest apps:** the 8 apps using the most CPU, the 8 using the most memory and the 4 using the most GPU, merged (at most 20 apps). For each: CPU %, memory, GPU % and how many processes it has. Apps are the same rows as the live view, so all of Chrome is one entry.
- **The app's names:** its row ID (for example `app:chrome.exe`), title, exe name and exe path, written once per file, so samples only refer to a number.

Seismo records nothing else: no window titles, no command lines, no file names that apps open, no keystrokes. The history never leaves the PC (Seismo has no network code).

## Two levels of detail

| Level | Detail | Kept for | One file per |
| --- | --- | --- | --- |
| Seconds | every sample, as taken | the last 1 to 2 hours | hour (UTC) |
| Minutes | one summary per minute: averages, peaks, and the busiest apps over the minute | the retention period, 24 hours by default (3 or 7 days in Settings) | day (UTC) |

A minute summary has the average and the peak of each total, so a 20-second CPU spike still shows on the 24-hour chart. File names use UTC, so daylight saving time never makes two files overlap. Times are shown in local time.

Expected size: about 330 bytes per second (1.2 MB per hour of seconds) and about 330 bytes per minute (under 0.5 MB per day). 24 hours take about 3 MB; 7 days about 6 MB. A hard cap of 64 MB deletes the oldest days first if it is ever reached.

Files are deleted whole, once everything in them is older than the period they are kept for. A minutes file covers a UTC day, so it can stay on disk up to a day longer than its minutes are shown.

**A wrong clock deletes nothing.** A PC can start with a clock that is far off (a flat CMOS battery, a restored virtual machine), and Windows corrects it a little later. Deleting by such a clock would wipe the history. So:

- Opening the history deletes no files.
- While recording, files are deleted only after 10 minutes have been recorded since Seismo started.
- Files dated in the future are never deleted for being in the future; they go once their time has passed.
- Shortening "Keep history for" in Settings deletes at once, because the user asked for it.
- If the clock steps back while Seismo runs, a minute that already has a summary does not get a second one.

## File format

Every file starts with a 16-byte header: the magic bytes `SEISMOH\0`, a format version (`u16`, now 1), two reserved bytes and the level's step in seconds (`u32`). Then records follow, each as:

| Field | Size | Meaning |
| --- | --- | --- |
| length | `u32` | length of kind + body |
| checksum | `u32` | CRC-32 (IEEE) of kind + body |
| kind | `u8` | 1 = app names, 2 = sample, 3 = event |
| body | length - 1 | little-endian fields; strings are a `u16` byte length and UTF-8 |

Percentages are stored in hundredths of a percent (`u16`), memory in KiB (`u32`, enough for 4 TiB), times in milliseconds since 1970 (`i64`).

**Crash safety.** Records are only ever appended. Each record is written with one `write` call. If Seismo or Windows stops in the middle of one, its checksum does not match: readers stop at the first bad record, and the writer cuts the file back to the last good record before it appends again. A file with an unknown version is ignored, and unknown record kinds are skipped, so a newer Seismo can add kinds.

**One writer.** The store holds `history.lock` open without sharing while it runs. A second Seismo cannot write to the same history; it is also stopped earlier, because Seismo runs as a single instance (see below).

**Lost minutes.** If Seismo is stopped before a minute is summarised (a crash, a forced shutdown), the next start rebuilds the missing minute summaries from the seconds files.

**Failed writes.** If a minute summary or an event cannot be written (for example, the disk is full), it waits in memory and is written with the next sample that succeeds. Seismo shows the problem in Settings and on the Rewind page meanwhile.

**Signing out.** When Windows signs out or shuts down, Seismo writes the events still going on before it is stopped.

## Events

Spikes are found while recording, with fixed rules:

| Event | Starts when | Ends when |
| --- | --- | --- |
| CPU | total CPU is at 90% or more for 30 seconds | it stays below 80% for 10 seconds |
| Memory | memory in use is at 90% or more for 30 seconds | it stays below 80% for 10 seconds |
| GPU | GPU is at 90% or more for 30 seconds | it stays below 80% for 10 seconds |

The gap between 90% and 80% keeps one long spike from turning into many short ones. A gap in recording (sleep, Seismo closed) ends an event. Each event keeps its start, end, peak and the app that used the most of that resource during it, for example "CPU 96% · cargo build". Events are stored in the minutes file of their day.

## Recording when the window is closed

History is only useful if it has no holes, so closing the window does not stop Seismo: it keeps recording with a small icon in the notification area (the system tray). Measured: about 8 MB of memory and 0.05% CPU. When the window is hidden, Seismo still samples every second but does not build table rows or draw anything. The tray menu has "Open Seismo" and "Quit". If the icon cannot be added (the taskbar is not ready yet at sign-in), Seismo tries again every second and, until it succeeds, minimizes the window instead of hiding it, so Seismo is never running out of reach.

- **Keep recording when the window is closed:** on by default. When off, closing the window quits Seismo.
- **Start with Windows:** off by default. When on, Seismo adds itself to the current user's `Run` key (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`) with `--background`, so it starts in the tray after sign-in. No admin rights are needed. Turning it off removes the entry.
- **Record history:** on by default. When off, nothing is written, and Rewind says so.
- **Delete history:** removes every history file after a confirmation.

**Single instance.** Opening Seismo while it already runs in the tray shows the running window instead of starting a second copy. A named mutex detects the first instance, and a message to its tray window brings it forward.

## Where the files are

`%LOCALAPPDATA%\Seismo\History`. Local, not roaming, so history never syncs to other PCs with a roaming profile.

## Consequences

- Seismo now writes about 1.2 MB per hour to disk while it runs. Writes go through the Windows file cache; Seismo never forces them to disk, so it does not wake the disk every second.
- Opening the history reads about 3 MB for 24 hours. This happens after the first frame, so it does not slow down start-up.
- The format is Seismo's own. It is documented here, and the tests cover reading damaged files.
