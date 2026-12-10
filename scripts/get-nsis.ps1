# Downloads NSIS 3.12, the installer builder, into tools\nsis-3.12 and checks that it is
# the published file. Prints the path of makensis.exe. Used on this PC and in the release
# workflow, so both build the installer with the same NSIS.
#
# NSIS: https://nsis.sourceforge.io, zlib/libpng license, released 19 April 2026.
# nsis-3.12.zip: MD5 757c22153dd8b90f5e297310d9966997 (as published on SourceForge),
# SHA-256 below.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts/get-nsis.ps1
param([string]$Dir)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Dir) { $Dir = Join-Path $root 'tools' }
$version = '3.12'
$sha256 = '56581F90DB321581C5381193D796FFFCF2D24B2F8FED2160A6C6A3BAA67F2C4F'
$url = "https://downloads.sourceforge.net/project/nsis/NSIS%203/$version/nsis-$version.zip"

$home_ = Join-Path $Dir "nsis-$version"
$makensis = Join-Path $home_ 'makensis.exe'
# The folder is extracted again every time from the zip whose SHA-256 was just checked, so
# a changed or stale NSIS folder (for example from a build cache) is never used.

New-Item -ItemType Directory -Force $Dir | Out-Null
$zip = Join-Path $Dir "nsis-$version.zip"
if (-not (Test-Path -LiteralPath $zip) -or (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha256) {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    for ($attempt = 1; ; $attempt++) {
        try {
            Invoke-WebRequest -Uri $url -OutFile $zip -UserAgent 'seismo-build' -UseBasicParsing -TimeoutSec 120
            break
        } catch {
            if ($attempt -ge 3) { throw }
            Start-Sleep -Seconds (5 * $attempt)
        }
    }
}
$got = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
if ($got -ne $sha256) {
    Remove-Item -LiteralPath $zip
    throw "nsis-$version.zip has SHA-256 $got, expected $sha256. Not using it."
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
if (Test-Path -LiteralPath $home_) { Remove-Item -LiteralPath $home_ -Recurse -Force }
[System.IO.Compression.ZipFile]::ExtractToDirectory($zip, $Dir)
if (-not (Test-Path -LiteralPath $makensis)) { throw "makensis.exe not found in $home_" }
$makensis
