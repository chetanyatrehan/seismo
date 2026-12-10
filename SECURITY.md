# Security policy

## Supported versions

Seismo is in pre-release. Security fixes go into the latest release only; there are no fixes for older versions. After 1.0.0, the latest 1.x release is supported.

| Version | Supported |
| --- | --- |
| Latest 0.x pre-release | Yes |
| Older releases | No |

## Reporting a vulnerability

Please do not open a public issue for a security problem.

1. Open the **Security** tab of this repository and choose **Report a vulnerability**. Only the maintainer can read the report.
2. If that button is missing, open an issue titled "Security contact" with no details, and the maintainer will reply with a private way to send them.

Include what you found, how to reproduce it, the Seismo version and your Windows version. You can expect a first reply within 7 days, and a fix or a plan within 30 days. Reporters are credited in the release notes unless they ask not to be.

## What Seismo does and does not do

- **No network access.** Seismo makes no network connections: no telemetry, no update check, no crash reports. Clippy rejects the standard library's socket types (`clippy.toml`), and cargo-deny bans HTTP, TLS and socket crates and the networking parts of the Windows API (`deny.toml`).
- **Local data only.** Settings (`%APPDATA%\Seismo\settings.ini`) and history (`%LOCALAPPDATA%\Seismo\History`) are stored in your user profile on this PC. The history holds CPU, memory and GPU numbers and the names and exe paths of the busiest apps; no window titles or file contents. The Startup page keeps the starts of Windows it has read, with each startup app's command line, in `%LOCALAPPDATA%\Seismo\boots.txt`.
- **No admin rights.** Seismo runs as a normal user and never asks to be elevated. When an action needs admin rights, such as ending a system process, Seismo says so.
- **Careful with processes.** Windows' critical processes cannot be ended from Seismo. A program that only uses one of their names (such as `csrss.exe`) is recognized by where it runs from, or by being openable by a normal user, which the real ones never are. Ending any process asks for confirmation, and Seismo checks that the process ID still belongs to the same process, because Windows reuses IDs.
- **Startup changes are your own and reversible.** "Start with Windows" adds one entry to your own `Run` key and removes it when turned off. Turning a startup entry off writes the same value Task Manager writes, and delaying one adds a task for your user in Task Scheduler (folder `\Seismo`) that runs with your normal rights; both can be undone. Only entries in your own Run key and Startup folder can be delayed.
- **Files it reads are checked.** The history store checks every record; `settings.ini` accepts only known values; `boots.txt` keeps only times that make sense.

### Known limits

These need a program already running as you, which could do the same harm without Seismo:

- Any program running as you can end Seismo, stop it from starting, or send its windows messages, as it can with any app.
- A program running as you can add a task to Seismo's Task Scheduler folder that is marked as one of Seismo's delays; the Startup page then shows it as a delay. Unmarked tasks in that folder are listed like any other.

## How this project limits supply-chain risk

- Dependencies are pinned to exact versions, and `Cargo.lock` is committed. CI and releases build with `--locked`, so the lockfile cannot change during a build.
- Every crate in the lockfile, direct or indirect, was published at least 14 days before it was added. CI and the release workflow check this (`scripts/check-dependency-age.ps1`). The only exceptions are listed, with the reason for each, in `scripts/dependency-age-exceptions.txt`, for example a security fix that is not 14 days old yet.
- cargo-deny checks every crate against the RustSec advisory database, allows only MIT-compatible licenses, and allows crates from crates.io only, with no git dependencies. It runs in CI and before every release.
- `unsafe` code is kept to the collector crate. Every `unsafe` block holds a single operation and has a `// SAFETY:` comment explaining why it is sound; Clippy enforces both rules. The other crates forbid `unsafe` entirely.
- GitHub Actions are pinned to commit SHAs. Workflows run with a read-only token; only the job that creates a draft release can write, and only the job that attests the release files can sign, and that job runs no code from the build.
- Dependabot waits 14 days before proposing new versions.
- NSIS, which builds the installer, is downloaded from its official site and refused unless its SHA-256 matches the one pinned in `scripts/get-nsis.ps1`.

## Release files

- Both files of a release, the installer and the portable zip, are built by the release workflow (`.github/workflows/release.yml`) from the tagged source on GitHub's Windows runners, with no build cache, and published as a draft first for review.
- `SHA256SUMS.txt` and the release page list the SHA-256 of each file. In PowerShell: `Get-FileHash .\Seismo-<version>-x64-setup.exe`.
- Releases built while the repository is public also have a build attestation: `gh attestation verify <file> --repo chetanyatrehan/seismo` shows the workflow run and commit each file came from. 0.1.0 was built before the repository was public and has none.
- The installer installs for the current user only and never asks for admin rights. The uninstaller removes what the installer added, offers to undo delayed startup apps, and asks before deleting history and settings.
- The files are not code-signed yet, so Windows SmartScreen may warn on the first run. See [docs/code-signing.md](docs/code-signing.md).
