# Checks that every crates.io package in Cargo.lock, direct or indirect, was published at
# least 14 days ago. Most malicious versions are found and removed within that window.
#
# Usage:   pwsh scripts/check-dependency-age.ps1 [-CacheFile path]
#          powershell -ExecutionPolicy Bypass -File scripts/check-dependency-age.ps1
# Exits with code 1 if a crate is too new. Fix that with scripts/cargo-cooldown.ps1.
param(
    [int]$Days = 14,
    # Another lockfile to check, for testing the script itself.
    [string]$LockFile,
    # A list of name@version entries already known to be old enough. An old version never
    # becomes new again, so CI keeps this file between runs and only checks what changed.
    [string]$CacheFile,
    # Versions the maintainer allowed early, with a reason for each.
    [string]$ExceptionsFile = (Join-Path (Split-Path $PSScriptRoot -Parent) 'scripts/dependency-age-exceptions.txt')
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path $PSScriptRoot -Parent
$now = [DateTime]::UtcNow
$headers = @{ 'User-Agent' = 'dependency-age-check/1.0' }

function Invoke-CratesApi([string]$Path) {
    for ($attempt = 1; ; $attempt++) {
        try {
            $result = Invoke-RestMethod -Uri "https://crates.io/api/v1/$Path" -Headers $headers -TimeoutSec 30
            # crates.io asks API clients to send at most one request per second.
            Start-Sleep -Milliseconds 1000
            return $result
        }
        catch {
            if ($attempt -ge 4) { throw }
            Start-Sleep -Seconds (2 * $attempt)
        }
    }
}

# PowerShell 7 turns JSON dates into DateTime values; Windows PowerShell 5.1 leaves strings.
function ConvertTo-Utc($Value) {
    if ($Value -is [DateTime]) { return $Value.ToUniversalTime() }
    return [DateTimeOffset]::Parse($Value, [Globalization.CultureInfo]::InvariantCulture).UtcDateTime
}

# Every package in Cargo.lock that comes from crates.io. Seismo's own crates have no source.
if (-not $LockFile) { $LockFile = Join-Path $root 'Cargo.lock' }
$lock = Get-Content $LockFile -Raw
$crates = @(
    foreach ($block in ($lock -split '\[\[package\]\]' | Select-Object -Skip 1)) {
        if ($block -match '(?m)^source = "(registry|sparse)\+') {
            [pscustomobject]@{
                Name    = [regex]::Match($block, '(?m)^name = "([^"]+)"').Groups[1].Value
                Version = [regex]::Match($block, '(?m)^version = "([^"]+)"').Groups[1].Value
            }
        }
    }
)
if ($crates.Count -eq 0) {
    'No crates.io packages in Cargo.lock.'
    exit 0
}

$known = @{}
if ($CacheFile -and (Test-Path $CacheFile)) {
    foreach ($entry in Get-Content $CacheFile) { $known[$entry] = $true }
}
$unchecked = @($crates | Where-Object { -not $known.ContainsKey("$($_.Name)@$($_.Version)") })
"$($crates.Count) crates.io packages in Cargo.lock, $($unchecked.Count) not checked before (minimum age: $Days days)."

# Step 1: one request per 50 crates. A crate that has not changed since the cut-off cannot
# have a version that is too new, so only the remaining crates need a closer look.
$names = @($unchecked | ForEach-Object { $_.Name } | Sort-Object -Unique)
$needsCheck = @{}
foreach ($name in $names) { $needsCheck[$name] = $true }
for ($i = 0; $i -lt $names.Count; $i += 50) {
    $chunk = $names[$i..([Math]::Min($i + 49, $names.Count - 1))]
    $query = ($chunk | ForEach-Object { 'ids[]=' + [uri]::EscapeDataString($_) }) -join '&'
    $page = Invoke-CratesApi "crates?per_page=100&$query"
    foreach ($crate in $page.crates) {
        if (($now - (ConvertTo-Utc $crate.updated_at)).TotalDays -ge $Days) { $needsCheck.Remove($crate.id) }
    }
}

# Step 2: the exact publish date of each locked version of a recently changed crate.
$tooNew = @()
$recentlyChanged = @($unchecked | Where-Object { $needsCheck.ContainsKey($_.Name) })
if ($recentlyChanged.Count) { "Exact publish dates needed for: $($recentlyChanged.Count)" }
foreach ($crate in $recentlyChanged) {
    $info = Invoke-CratesApi "crates/$($crate.Name)/$($crate.Version)"
    $published = ConvertTo-Utc $info.version.created_at
    $age = ($now - $published).TotalDays
    if ($age -lt $Days) {
        $tooNew += [pscustomobject]@{
            Crate     = $crate.Name
            Version   = $crate.Version
            Published = $published.ToString('yyyy-MM-dd')
            AgeInDays = [Math]::Floor($age)
        }
    }
}

# Remember every locked version that passed. Versions no longer in Cargo.lock are dropped.
if ($CacheFile) {
    $failed = @{}
    foreach ($crate in $tooNew) { $failed["$($crate.Crate)@$($crate.Version)"] = $true }
    $passed = $crates | ForEach-Object { "$($_.Name)@$($_.Version)" } |
        Where-Object { -not $failed.ContainsKey($_) } | Sort-Object -Unique
    $dir = Split-Path $CacheFile -Parent
    if ($dir) { New-Item -ItemType Directory -Force $dir | Out-Null }
    Set-Content -Path $CacheFile -Value $passed -Encoding ascii
}

# Approved early versions: listed every time so they are never forgotten.
$allowed = @{}
if ($ExceptionsFile -and (Test-Path $ExceptionsFile)) {
    foreach ($line in Get-Content $ExceptionsFile) {
        $entry = ($line -split '#', 2)[0].Trim()
        if ($entry) { $allowed[$entry] = ($line -split '#', 2)[1] }
    }
}
$excepted = @($tooNew | Where-Object { $allowed.ContainsKey("$($_.Crate)@$($_.Version)") })
$tooNew = @($tooNew | Where-Object { -not $allowed.ContainsKey("$($_.Crate)@$($_.Version)") })
if ($excepted.Count) {
    "`nAllowed by scripts/dependency-age-exceptions.txt:"
    $excepted | ForEach-Object { "  $($_.Crate)@$($_.Version) ($($_.AgeInDays) days):$($allowed["$($_.Crate)@$($_.Version)"])" }
}
$locked = @{}
foreach ($crate in $crates) { $locked["$($crate.Name)@$($crate.Version)"] = $true }
foreach ($entry in $allowed.Keys) {
    if (-not $locked.ContainsKey($entry)) { "  Reminder: $entry is no longer in Cargo.lock; remove it from the exceptions file." }
    elseif (-not ($excepted | Where-Object { "$($_.Crate)@$($_.Version)" -eq $entry })) { "  Reminder: $entry is now old enough; remove it from the exceptions file." }
}

if ($tooNew.Count) {
    "`nThese locked crates are younger than $Days days:"
    $tooNew | Format-Table -AutoSize | Out-String -Width 200
    'Downgrade them with: scripts/cargo-cooldown.ps1 name@version [name@version ...]'
    exit 1
}
"All $($crates.Count) crates are at least $Days days old, or allowed by an approved exception."
