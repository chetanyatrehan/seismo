# 0006: How Seismo is packaged and released

**Status:** accepted
**Date:** 2026-12-10

## Two files, one build

Each release has two files, made from the same release build of `seismo.exe`:

| File | For | What it does |
| --- | --- | --- |
| `Seismo-<version>-x64-setup.exe` | Most people | Installs for the current user only, into `%LOCALAPPDATA%\Programs\Seismo`, without admin rights. Start menu shortcut, an optional desktop shortcut, an entry in Settings, Apps, and `seismo` in the Run box (App Paths). |
| `Seismo-<version>-x64-portable.zip` | People who do not install apps | One folder, `Seismo-<version>`, with `seismo.exe`, `README.txt`, `LICENSE.txt` and `THIRD-PARTY-NOTICES.txt`. |

`SHA256SUMS.txt` lists the SHA-256 of both, in the format `sha256sum -c` reads.

`scripts/package.ps1` makes all three from a clean checkout. CI runs it on every push, so a broken installer or a dependency without a license file fails before a release, not during one.

## The installer

The installer is built with [NSIS](https://nsis.sourceforge.io) 3.12 (`packaging/seismo.nsi`), a small, long-lived open source installer builder that handles per-user installs well. Alternatives:

- **MSI (WiX).** The Windows standard for managed installs, but per-user MSIs are awkward, and the extra machinery buys nothing for a single exe.
- **MSIX.** Clean installs and updates, but it needs a code-signing certificate to install at all, and it runs apps in a container that changes paths such as `%LOCALAPPDATA%`, which Seismo's history and settings rely on.
- **Only a zip.** Simple, but no Start menu entry and no clean uninstall.

`scripts/get-nsis.ps1` downloads NSIS from SourceForge and refuses it unless its SHA-256 matches the one written in the script.

What the installer does, in order:

1. Refuses to run twice at once, on 32-bit Windows, or on Windows older than 10.
2. Skips the folder page when Seismo is already installed: an update always goes into the installed folder, so no old copy is left behind still starting at sign-in.
3. Closes a running Seismo (installed or portable) with the new `seismo.exe --quit`, which works like "Quit Seismo" in the tray menu, so the history is written, and waits for its process to end, so the exe can be replaced. Exit codes: 0 when none was running, 3 when one was closed, 1 when it is still running after 10 seconds, which makes setup ask to retry. If the exe cannot be started at all, setup stops with a message instead of guessing.
4. Copies the files, writes the uninstaller, the shortcut, App Paths and the Installed apps entry (with the version, size, publisher and links). A desktop shortcut is made only if asked for on the last page, and remembered.
5. A silent update (`/S`) starts Seismo again in the notification area if it was running; an interactive one offers "Open Seismo now".

The uninstaller:

1. Closes Seismo the same way. If its exe cannot start, it is not running, and the uninstaller goes on.
2. If Seismo delays startup apps (Startup page, "Delay 60 s"), asks whether to start them with Windows again (`seismo.exe --undo-delays`, the same undo as the Startup page). If not, they keep starting a minute late without Seismo. A silent uninstall undoes them, so nothing is left that the user may not know about.
3. Removes "Start with Windows" only if it starts this copy, so a portable copy's entry is left alone.
4. Removes the files, the Start menu shortcut, the desktop shortcut only if setup made it, and the registry entries, then asks whether to delete the history and settings too. A silent uninstall keeps them.

Settings, history and delays belong to the Windows user, not to one copy: the installed copy and a portable copy share them. So the uninstaller's question about delays also covers delays a portable copy made, and closing Seismo closes whichever copy is running.

How this was tested: a silent install into a test folder, an upgrade while that copy was running (it closed with exit code 0 and its history was written), and a silent uninstall, checking every file, registry value and shortcut after each step. The installer pages were checked at 125% display scale.

## Notices

`scripts/third-party-notices.ps1` writes `THIRD-PARTY-NOTICES.txt` for every crate compiled into `seismo.exe` (from `cargo tree`: normal dependencies for Windows x64, without procedural macros, which leave no code in the exe) and for the Rust standard library. Each crate's license files are copied unchanged; a text shared by several crates is printed once. Four crate families publish their packages without license files, so their repositories' files are kept in `scripts/notices`. A new crate with no license file anywhere fails the script, and so CI.

Settings, About in Seismo opens the file, and shows the About Slint panel the Slint Royalty-free License asks for.

## Reproducible zip

The zip's entries are in a fixed order, with forward slashes, and every file is dated at the last commit's time in UTC. Built twice from the same commit, the zip had the same SHA-256. The time zone of the PC that builds it does not appear in it.

## The release workflow

`.github/workflows/release.yml` runs when a version tag (`v1.2.3`) is pushed:

1. Checks that the tag matches the version in `Cargo.toml`.
2. Runs the tests and `scripts/package.ps1` on a clean checkout, with no build cache.
3. Writes the release notes from the version's section of `CHANGELOG.md` (the build fails without one), with download links and the checksums.
4. When the repository is public, attests where the two files were built ([artifact attestations](https://docs.github.com/actions/security-for-github-actions/using-artifact-attestations)), so anyone can check them with `gh attestation verify`.
5. Creates a **draft** release with the files. Nothing is published until the maintainer reads the draft and publishes it.

Only the last job can write to the repository, and only to create the draft. Run by hand, the workflow builds the files without a release, to check them.

## Not signed yet

`seismo.exe` and the installer are not code-signed, so Windows SmartScreen may warn on the first run. See [code signing](../code-signing.md) for the options and their trade-offs.
