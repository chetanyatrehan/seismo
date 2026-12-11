# Writes the notes for a GitHub release: the version's section of CHANGELOG.md, then how to
# download, install and check the files, with the checksums from dist\SHA256SUMS.txt.
# Fails if CHANGELOG.md has no section for the version, so a release always says what
# changed.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts/release-notes.ps1 -Version 1.0.0 -Out notes.md
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Out,
    [string]$Sums,
    # owner/name, for the download links. GitHub Actions sets GITHUB_REPOSITORY.
    [string]$Repo = $(if ($env:GITHUB_REPOSITORY) { $env:GITHUB_REPOSITORY } else { 'chetanyatrehan/seismo' }),
    # Another changelog, for testing this script.
    [string]$Changelog,
    # For test builds without a tag: a missing section is noted instead of failing.
    [switch]$AllowMissing
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Sums) { $Sums = Join-Path $root 'dist\SHA256SUMS.txt' }
if (-not $Changelog) { $Changelog = Join-Path $root 'CHANGELOG.md' }
$base = "https://github.com/$Repo"

$text = [System.IO.File]::ReadAllText($Changelog) -replace "`r`n", "`n"
# A section starts with "## 1.0.0" or "## [1.0.0]", maybe followed by a date.
# Nothing may follow the version directly, so 1.0.1 never matches "## 1.0.10" or "## 1.0.1-rc.1".
$pattern = '(?ms)^## \[?' + [regex]::Escape($Version) + '\]?(?![\w.-])(?:[^\n]*)\n(.*?)(?=^## |\z)'
$match = [regex]::Match($text, $pattern)
if ($match.Success -and $match.Groups[1].Value.Trim()) {
    $changes = $match.Groups[1].Value.Trim() -replace '(?m)^### ', '#### '
} elseif ($AllowMissing) {
    $changes = "(CHANGELOG.md has no section for $Version yet.)"
} else {
    throw "CHANGELOG.md has no section for $Version. Add '## $Version - <date>' before releasing."
}

# Links to files in the repository (for example docs/accessibility.md) point at this tag's
# copy, since a release page has no folder of its own to be relative to.
$changes = [regex]::Replace($changes, '\]\((?![a-z]+:|#)([^)]+)\)', ('](' + $base + '/blob/v' + $Version + '/$1)'))

$sumLines = (Get-Content -LiteralPath $Sums) | Where-Object { $_.Trim() }
$setup = "Seismo-$Version-x64-setup.exe"
$zip = "Seismo-$Version-x64-portable.zip"

$notes = @"
Seismo $Version for Windows 10 and 11 (64-bit).

## Download

| File | What it is |
| --- | --- |
| [$setup]($base/releases/download/v$Version/$setup) | Installer, for you only: no admin rights. Start menu shortcut, uninstall from Settings, Apps. |
| [$zip]($base/releases/download/v$Version/$zip) | Portable: unzip anywhere and open ``seismo.exe``. Nothing is installed. |

Seismo is not code-signed yet, so Windows may show "Windows protected your PC" the first time. Click **More info**, then **Run anyway**.

## What changed

$changes

## Check the download

SHA-256 checksums (also in ``SHA256SUMS.txt``):

``````
$($sumLines -join "`n")
``````

In PowerShell: ``Get-FileHash .\$setup``. Both files were built from this tag by the [release workflow]($base/actions/workflows/release.yml) on GitHub's Windows runners, and each has a build attestation that shows the workflow run and commit it came from: ``gh attestation verify .\$setup --repo $Repo``.
"@
[System.IO.File]::WriteAllText($Out, ($notes -replace "`r`n", "`n"), (New-Object System.Text.UTF8Encoding $false))
"Wrote $Out"
