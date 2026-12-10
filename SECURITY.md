# Security policy

## Supported versions

Nothing has been released yet. After 1.0.0, only the latest release receives fixes.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private reporting instead: open the **Security** tab of this repository and choose **Report a vulnerability**.

You should get a reply within 7 days.

## What Seismo does and does not do

- **No network access.** Seismo makes no network connections: no telemetry, no update check, no crash reports. Clippy rejects the standard library's socket types (`clippy.toml`), and cargo-deny bans HTTP, TLS and socket crates (`deny.toml`).
- **Local data only.** Settings (`%APPDATA%\Seismo\settings.ini`) and history (`%LOCALAPPDATA%\Seismo\History`) are stored in your user profile on this PC. The history holds CPU, memory and GPU numbers and the names and exe paths of the busiest apps; no window titles, command lines or file contents. "Start with Windows" adds one entry to your own `Run` key and removes it when turned off. On the Startup page, turning an entry off writes the same value Task Manager writes, and delaying it adds a task for your user in Task Scheduler (folder `\Seismo`); nothing is deleted, and both can be undone.
- **No admin rights.** Seismo runs as a normal user and never asks to be elevated. When an action needs admin rights, such as ending a system process, Seismo says so.
- **Careful with processes.** Protected system processes cannot be ended from Seismo, and ending any process asks for confirmation.

## How this project limits supply-chain risk

- Dependencies are pinned to exact versions, and `Cargo.lock` is committed. CI builds with `--locked`, so the lockfile cannot change during a build.
- Every crate in the lockfile, direct or indirect, was published at least 14 days before it was added. CI checks this on every push (`scripts/check-dependency-age.ps1`). The only exceptions are listed, with the reason for each, in `scripts/dependency-age-exceptions.txt`, for example a security fix that is not 14 days old yet.
- cargo-deny checks every crate against the RustSec advisory database, allows only MIT-compatible licenses, and allows crates from crates.io only, with no git dependencies.
- `unsafe` code is kept to the collector crate. Every `unsafe` block holds a single operation and has a `// SAFETY:` comment explaining why it is sound; Clippy enforces both rules. The other crates forbid `unsafe` entirely.
- GitHub Actions are pinned to commit SHAs and run with a read-only token.
- Dependabot waits 14 days before proposing new versions.

## Release files

- Both files of a release, the installer and the portable zip, are built by the release workflow (`.github/workflows/release.yml`) from the tagged source on GitHub's Windows runners, with no build cache, and published as a draft first for review.
- `SHA256SUMS.txt` and the release page list the SHA-256 of each file. In PowerShell: `Get-FileHash .\Seismo-<version>-x64-setup.exe`.
- Once the repository is public, each file also has a build attestation: `gh attestation verify <file> --repo chetanyatrehan/seismo` shows the workflow run and commit it came from.
- The installer installs for the current user only and never asks for admin rights. The uninstaller removes what the installer added, offers to undo delayed startup apps, and asks before deleting history and settings.
- The files are not code-signed yet, so Windows SmartScreen may warn on the first run. See [docs/code-signing.md](docs/code-signing.md).
