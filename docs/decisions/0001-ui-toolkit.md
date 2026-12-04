# 0001: UI toolkit

**Status:** accepted: Slint 1.19 with the software renderer, under the Slint Royalty-free License 2.0.
**Date:** 2026-12-04

## The question

Seismo needs its own native UI: no web runtime, because a browser engine alone would break the budget of under 200 ms to the first window and under 30 MB of memory. Which native option should it use?

## What was built

The same small window in three toolkits: a live list of apps (processes grouped by name, with CPU and memory) and a 60-second CPU trace on ruled paper, updated every second, in the Seismograph colours. All three use the same sampling code (`prototypes/common`), which reads every process with one `NtQuerySystemInformation` call.

The `prototypes/` folder was removed after the decision. Its code is in the Git history: check out commit `669f58a` to build and measure it again.

| Prototype | Toolkit | Renderer |
| --- | --- | --- |
| `prototypes/win32` | Plain Win32 window, drawn with Direct2D and DirectWrite (`windows` 0.62.2) | GPU through Direct2D, ClearType text |
| `prototypes/slint` | Slint 1.19.0, declarative `.slint` markup | Software renderer (CPU only) |
| `prototypes/egui` | egui / eframe 0.37.0, immediate mode | wgpu (Direct3D 12), and a second build with glow (OpenGL) |

iced was not built: like egui it renders through wgpu, so it would carry the same GPU start-up and memory cost, and its accessibility support is the least complete of the options.

## Measurements

Measured with `scripts/bench.ps1` on 2026-12-04: a mid-range Windows 11 laptop, display scaling 125%. Release builds with LTO. Each build was started 10 times; memory and CPU were read after 30 seconds of idle with the window open and updating once per second. Other apps were running, as on a normal PC.

| Build | Painted on screen (median) | Own first frame (median) | Private working set | Commit | Idle CPU | Exe size | Crates in the Windows build |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Win32 + Direct2D | **220 ms** | 166 ms | **8.5 MB** | 16.1 MB | 0.08% | **182 KB** | **15** |
| Slint (software) | 263 ms | not reported* | 9.0 MB | 10.0 MB | 0.07% | 8,628 KB | 236 |
| egui (glow) | 694 ms | 500 ms | 131.3 MB | 165.5 MB | 0.13% | 4,102 KB | 109 |
| egui (wgpu) | 1,001 ms | 829 ms | 174.7 MB | 458.8 MB | 0.16% | 8,604 KB | 138 |

- **Painted on screen** is measured from outside the app, the same way for every build: from process creation until the screen shows the paper-grey background inside the window. It includes the time Windows takes to put the frame on screen. This is the number the 200 ms budget is judged on.
- **Own first frame** is reported by the app itself after its first frame is drawn. *Slint's software renderer cannot report the end of a frame, so its number (64 ms) only marks the start of its event loop and is left out.
- **Private working set** is the number Task Manager shows in its Memory column.
- Idle CPU is a share of all 12 logical CPUs. All builds are well under the 0.5% budget.
- These are warm starts: Windows had the files in memory. Cold starts after a reboot are measured by hand in M6.

**Against the budget:** egui misses the memory budget four to six times over, and its start-up by 3.5 to 5 times; the GPU driver it loads is the cost. Win32 and Slint both stay far under 30 MB. Neither is under 200 ms on screen yet: Win32 is 20 ms over and Slint 63 ms over. In Win32, the time between the window appearing (69 ms) and the first frame (166 ms) is spent creating the Direct2D and DirectWrite objects and taking the first sample, which can be overlapped. In Slint, most of the 195 ms between the window appearing and the first paint happens inside the toolkit.

## Other criteria

| | Win32 + Direct2D | Slint | egui |
| --- | --- | --- | --- |
| Text | ClearType, exactly like other Windows apps | Grayscale anti-aliasing, clean at 125% | Grayscale, from its own glyph atlas |
| Custom drawing (traces, ruled paper, event picks) | Full control | Good (`Path`, `Rectangle`); paths need care, for example `fit: fill` | Full control through the painter |
| Display scaling 100% to 200% | Handled in the prototype (per-monitor DPI v2) | Built in | Built in |
| Screen readers | Must be added: native controls (menus, dialogs, edit box) are accessible already; the custom-drawn table and graphs need UI Automation, for example through the `accesskit_windows` crate | Built in (AccessKit) | Built in (AccessKit) |
| High contrast mode | Read the system colours and switch palette ourselves | Ourselves | Ourselves |
| Widgets (scrolling, text input, menus, dialogs) | Native Win32 controls where they exist; tables and graphs drawn by hand | Many built in (`ListView`, `LineEdit`, `ScrollView`, `StandardTableView`) | Many built in |
| Work per feature | Highest | Medium | Lowest |
| `unsafe` code | Much, wrapped in small functions in `seismo-collect` and a UI crate | Almost none in our code | Almost none in our code |

## Licenses

| | License | What it asks of Seismo (MIT) |
| --- | --- | --- |
| `windows` (Microsoft) | MIT OR Apache-2.0 | Nothing beyond keeping the notices |
| egui / eframe | MIT OR Apache-2.0 | Nothing, but its bundled default fonts are OFL-1.1 and Ubuntu-font-1.0 (the prototype turns them off and uses the Windows fonts) |
| Slint | GPL-3.0-only OR Slint Royalty-free 2.0 OR commercial | Under the Royalty-free license: show the `AboutSlint` widget in an About screen, or the "Made with Slint" badge on the download page. Under GPLv3: Seismo's own files can stay MIT, but the distributed binary is under the GPL. The Royalty-free license is not an OSI open-source license. |

`cargo deny check` on the prototypes confirms this: the only license rejections are the Slint crates and egui's default fonts.

## Dependency notes from building the prototypes

- 33 crates in the prototypes' lockfile were younger than 14 days. `scripts/cargo-cooldown.ps1` moved 30 of them to older versions; the three below were kept on purpose.
- `pin-project-lite` 0.2.19 (2 days old) was kept: every earlier version was yanked, and 0.2.19 fixes soundness bugs. Accepted by the maintainer.
- `url` 2.5.9 and `form_urlencoded` 1.2.3 (13 days old) were kept: `url` 2.5.8 has a known stack-overflow issue (RUSTSEC-2026-0592), fixed in 2.5.9.
- The Win32 prototype compiled only crates from the `windows` family plus `syn`, `quote` and `proc-macro2`, all older than 14 days.

## Fonts

The mockup asked for Cascadia Mono, but Cascadia Mono is not installed with Windows: it ships inside Windows Terminal. Every prototype therefore uses **Consolas**, which is on every Windows PC, for numbers, and **Segoe UI Variable** for text. The mockup already rendered with Consolas on the maintainer's PC, so it looks the same.

## Recommendation (before the decision)

**Win32 + Direct2D**, with native Win32 controls where Windows has them (menus, confirmation dialogs, the filter box, tooltips) and Direct2D for the tables, traces and timelines.

- It is the only option that can meet every number in the budget with room to spare: 8.5 MB of memory, a 182 KB exe, and the first frame 20 ms from the 200 ms target with obvious ways to close the gap.
- It has 15 dependencies, all from Microsoft's `windows-rs`. That is the strongest supply-chain story, and it keeps the MIT license free of conditions.
- Text and controls look and behave like Windows, which a task manager should.
- The cost is more code per feature and more `unsafe` code, and accessibility must be built deliberately (M6 has an accessibility pass; AccessKit can be added for the custom-drawn parts).

**Slint** is the alternative if development speed matters more than the last 50 ms and the 8.6 MB exe: its memory and idle CPU are as good as Win32, its accessibility is built in, and its markup is easy to read. It needs the About-screen attribution and brings 236 crates.

**egui** is not recommended: it misses the memory budget by more than 100 MB.

## Decision

**Slint**, chosen by the maintainer on 2026-12-04.

Why: Win32 + Direct2D needs much more code for every feature and much more `unsafe` code in the UI, and screen reader support would have to be built by hand. Slint matches Win32 on memory (9.0 MB) and idle CPU (0.07%), has accessibility built in, and its markup is easy to read and explain. The larger exe (8.6 MB) and dependency tree (236 crates) are accepted; the same dependency checks apply to every crate.

What follows from it:

- **Renderer:** the software renderer, as measured. It loads no GPU driver, which keeps memory low.
- **License:** the Slint Royalty-free License 2.0, so Seismo's code and binaries stay MIT. Its condition is met in two places: the `AboutSlint` widget in Seismo's About screen, and the "Made with Slint" badge on the website's download page. `deny.toml` will allow `LicenseRef-Slint-Royalty-free-2.0` for the Slint crates only.
- **Start-up:** 263 ms on screen looked 63 ms over the budget. M1 found why (see below): most of the gap is the Windows window-opening animation, not Slint.

## Follow-up in M1: what the start-up time is made of

Measured on 2026-12-04 with the real live view (release build, same PC). `scripts/bench.ps1` now reads the app's own first frame with `PrintWindow` ("drew") as well as the screen ("on screen"), and the app logs its milestones when `SEISMO_STARTUP_LOG` names a file.

| Milestone | Time since process creation |
| --- | --- |
| `main` starts (loading the exe and its DLLs) | 14 ms |
| Slint window created | 59 ms |
| First sample taken and rows set | 69 ms |
| Event loop running | 70 ms |
| **First frame drawn by the app** | **136 ms** |
| Frame fully on screen | 268 ms |

- An empty Slint window draws at 116 ms and is fully on screen at 223 ms. The 100 to 150 ms between "drew" and "on screen" is the Windows 11 window-opening animation, which every app gets.
- Seismo's own work before the first frame (sampling 280 processes, building the rows) takes about 10 ms. Drawing the iconfx icons costs about 30 ms; Slint can pre-render images at build time only together with fonts, which would mean embedding Microsoft's fonts, so the icons stay as they are for now.
- The budget is therefore judged on the first frame the app draws: 136 ms, under 200 ms. The README reports both numbers.
- The M0 numbers above were taken from the screen, so they include the animation for every toolkit alike; the comparison between toolkits still holds.
- **`unsafe` code:** stays in `seismo-collect`, where Windows APIs are called; the UI crate has none.
- **Fonts:** Segoe UI Variable for text and Consolas for numbers, both installed with Windows.
