# Contributing

## Setup

Seismo builds on Windows 10 or 11 (64-bit). You need:

- [rustup](https://rustup.rs). The exact Rust version is pinned in `rust-toolchain.toml`, and rustup installs it the first time you run a cargo command in this folder.
- Visual Studio Build Tools with the **Desktop development with C++** workload, which provides the MSVC linker.

```powershell
git clone https://github.com/chetanyatrehan/seismo.git
cd seismo
cargo build
```

## Repository layout

| Path | What it holds |
| --- | --- |
| `crates/seismo-core/` | Shared data types. No Windows calls and no I/O |
| `crates/seismo-collect/` | Reads metrics from Windows. The only crate allowed to use `unsafe` |
| `crates/seismo-history/` | The Rewind store: files, minute summaries, retention and spike events. No `unsafe` and no dependencies |
| `crates/seismo-diagnose/` | The "Why is my PC slow?" rules, as pure functions |
| `crates/seismo-app/` | The UI and the `seismo.exe` binary |
| `scripts/` | Dependency checks and the benchmark (`bench.ps1`); later, the installer scripts |

## Commands

| Command | What it does |
| --- | --- |
| `cargo run -p seismo-app` | Builds and starts Seismo |
| `cargo test --workspace` | Runs every test |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lints; CI fails on any warning |
| `cargo fmt --all` | Formats the code |
| `cargo deny check` | Checks licenses, advisories, banned crates and sources (install with `cargo install cargo-deny --version 0.22.0 --locked`) |
| `pwsh scripts/check-dependency-age.ps1` | Checks that every locked crate is at least 14 days old |

The scripts also run in Windows PowerShell 5.1: `powershell -ExecutionPolicy Bypass -File scripts/check-dependency-age.ps1`.

Tests that change something must work on placeholders only: registry keys named `Software\SeismoTest...`, a Task Scheduler folder named `SeismoTest...`, and commands such as `cmd.exe /c exit`. Never test on the real startup entries or apps.

Seismo runs as one copy per sign-in session. If it is running in the notification area, `cargo run` only brings that copy forward: quit it first (right-click its icon, Quit Seismo).

These environment variables help when testing and measuring:

| Variable | Effect |
| --- | --- |
| `SEISMO_HISTORY_DIR` | Records into this folder instead of `%LOCALAPPDATA%\Seismo\History`, so tests do not touch your real history |
| `SEISMO_THEME` | `light` or `dark` for this run, whatever the setting says |
| `SEISMO_PAGE` | `rewind`, `startup`, `why`, `alerts` or `settings` opens that page first, for screenshots |
| `SEISMO_PALETTE` | Opens the command palette with this text typed, for screenshots |
| `SEISMO_BOOTS_FILE` | Saves the starts of Windows to this file instead of `%LOCALAPPDATA%\Seismo\boots.txt` |
| `SEISMO_STARTUP_LOG` | Writes start-up milestones, in ms, to this file |

## Unsafe code

Calls to Win32 APIs need `unsafe`. Keep them in `seismo-collect`, wrap each one in a small safe function, and write a `// SAFETY:` comment above every `unsafe` block that says why the call is sound, for example which handle is valid and who closes it. One unsafe operation per block.

## Adding a dependency

Every new dependency needs a reason in the pull request, plus its downloads, last release date and maintainers.

1. Add it with an exact version that is at least 14 days old: `name = "=1.2.3"`.
2. Run `pwsh scripts/check-dependency-age.ps1`. The 14-day rule covers indirect dependencies too. If it reports crates that are too new, downgrade them with `pwsh scripts/cargo-cooldown.ps1 name@version ...`. When a newer version is needed sooner, for example for a security fix, the maintainer can approve it in `scripts/dependency-age-exceptions.txt` with a reason; remove the entry once the version is 14 days old.
3. Run `cargo deny check`.

Crates that use the network are not accepted.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/): `feat:`, `fix:`, `docs:`, `test:`, `build:`, `ci:`, `chore:`, `refactor:`, `perf:`, `style:`. Keep each commit to one logical change.
