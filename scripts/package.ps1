# Builds a Seismo release into dist\:
#
#   Seismo-<version>-x64-setup.exe      per-user installer (NSIS), no admin rights
#   Seismo-<version>-x64-portable.zip   seismo.exe with README, LICENSE and notices
#   SHA256SUMS.txt                      checksums of both, in sha256sum format
#
# Steps: release build, checks on the exe, THIRD-PARTY-NOTICES.txt, the zip, the
# installer, the checksums. Everything comes from the source in this folder.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts/package.ps1 [-OutDir dist] [-Makensis path]
param(
    [string]$OutDir,
    [string]$Makensis
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $OutDir) { $OutDir = Join-Path $root 'dist' }
# A relative folder is relative to the current folder, also in an interactive session.
if (-not [System.IO.Path]::IsPathRooted($OutDir)) { $OutDir = Join-Path (Get-Location).Path $OutDir }
$OutDir = [System.IO.Path]::GetFullPath($OutDir)

# The version is the workspace version in Cargo.toml.
$cargoToml = [System.IO.File]::ReadAllText((Join-Path $root 'Cargo.toml'))
if ($cargoToml -notmatch '(?ms)^\[workspace\.package\].*?^version\s*=\s*"(\d+\.\d+\.\d+)"') {
    throw 'No version in [workspace.package] of Cargo.toml'
}
$version = $Matches[1]
$name = "Seismo-$version"
Write-Host "Packaging Seismo $version"

# 1. Release build. Cargo's JSON messages name the build script's output folder, where
#    the icon was written.
Push-Location $root
try {
    $messages = cargo build --release --locked -p seismo-app --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
} finally {
    Pop-Location
}
$outDirOfBuild = $null
foreach ($line in $messages) {
    if ($line -match '"reason":"build-script-executed"' -and $line -match '"package_id":"[^"]*seismo-app') {
        if ($line -match '"out_dir":"([^"]+)"') { $outDirOfBuild = $Matches[1] -replace '\\\\', '\' }
    }
}
if (-not $outDirOfBuild) { throw 'The build did not report seismo-app''s build script output folder' }
$icon = Join-Path $outDirOfBuild 'seismo.ico'
$bitmap = Join-Path $outDirOfBuild 'seismo-setup.bmp'
$exe = Join-Path $root 'target\release\seismo.exe'
foreach ($f in $icon, $bitmap, $exe) { if (-not (Test-Path -LiteralPath $f)) { throw "Missing $f" } }

# 2. Checks on the exe: its version information matches, and it is a windowed (GUI) exe.
$info = (Get-Item -LiteralPath $exe).VersionInfo
if ($info.ProductVersion -ne $version -or $info.FileDescription -ne 'Seismo') {
    throw "seismo.exe says '$($info.FileDescription)' $($info.ProductVersion), expected Seismo $version"
}
$bytes = [System.IO.File]::ReadAllBytes($exe)
$pe = [BitConverter]::ToInt32($bytes, 0x3C)
$subsystem = [BitConverter]::ToUInt16($bytes, $pe + 24 + 68)
if ($subsystem -ne 2) { throw "seismo.exe has subsystem $subsystem, expected 2 (Windows GUI)" }

# 3. The files that go with the exe.
$stageRoot = Join-Path $OutDir 'stage'
$stage = Join-Path $stageRoot $name
if (Test-Path -LiteralPath $stageRoot) { Remove-Item -LiteralPath $stageRoot -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item -LiteralPath $exe -Destination $stage
function Write-CrlfText([string]$path, [string]$text) {
    $text = ($text -replace "`r`n", "`n") -replace "`n", "`r`n"
    [System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding $false))
}
Write-CrlfText (Join-Path $stage 'LICENSE.txt') ([System.IO.File]::ReadAllText((Join-Path $root 'LICENSE')))
$readme = [System.IO.File]::ReadAllText((Join-Path $root 'packaging\README.txt')).Replace('{{VERSION}}', $version)
Write-CrlfText (Join-Path $stage 'README.txt') $readme
& (Join-Path $PSScriptRoot 'third-party-notices.ps1') -Out (Join-Path $stage 'THIRD-PARTY-NOTICES.txt')
if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) { throw 'third-party-notices.ps1 failed' }

# 4. The portable zip: one folder, Seismo-<version>, with forward slashes in the entry
#    names and every file dated at the last commit (UTC), so the same source gives the same
#    zip on any PC.
$zip = Join-Path $OutDir "$name-x64-portable.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip }
$stamp = [DateTimeOffset]::Parse((git -C $root log -1 --format=%cI))
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($file in 'seismo.exe', 'README.txt', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt') {
        # The entry's date is set before its data is written: zip dates have no time zone,
        # so the commit time in UTC gives every PC the same zip.
        $entry = $archive.CreateEntry("$name/$file", [System.IO.Compression.CompressionLevel]::Optimal)
        $entry.LastWriteTime = New-Object DateTimeOffset ($stamp.UtcDateTime.Ticks, [TimeSpan]::Zero)
        $out = $entry.Open()
        $in = [System.IO.File]::OpenRead((Join-Path $stage $file))
        try { $in.CopyTo($out) } finally { $in.Dispose(); $out.Dispose() }
    }
} finally {
    $archive.Dispose()
}

# 5. The installer.
if (-not $Makensis) { $Makensis = & (Join-Path $PSScriptRoot 'get-nsis.ps1') }
if (-not (Test-Path -LiteralPath $Makensis)) { throw "makensis.exe not found at $Makensis" }
$setup = Join-Path $OutDir "$name-x64-setup.exe"
if (Test-Path -LiteralPath $setup) { Remove-Item -LiteralPath $setup }
& $Makensis /V2 /INPUTCHARSET UTF8 "/DVERSION=$version" "/DSTAGE=$stage" "/DICON=$icon" "/DBITMAP=$bitmap" "/DOUTFILE=$setup" (Join-Path $root 'packaging\seismo.nsi')
if ($LASTEXITCODE -ne 0) { throw "makensis failed ($LASTEXITCODE)" }

# 6. Checksums, in the format `sha256sum -c` reads.
$sums = foreach ($f in $setup, $zip) {
    '{0}  {1}' -f (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant(), (Split-Path $f -Leaf)
}
[System.IO.File]::WriteAllText((Join-Path $OutDir 'SHA256SUMS.txt'), (($sums -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding $false))

Write-Host ''
foreach ($f in $setup, $zip, (Join-Path $OutDir 'SHA256SUMS.txt')) {
    $item = Get-Item -LiteralPath $f
    Write-Host ('{0,-34} {1,8:N1} MB' -f $item.Name, ($item.Length / 1MB))
}
Write-Host ''
$sums | ForEach-Object { Write-Host $_ }
