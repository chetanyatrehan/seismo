# Downgrades crates in Cargo.lock that were published less than 14 days ago to the newest
# compatible version that is at least 14 days old. Run it with the crates that
# scripts/check-dependency-age.ps1 reported.
#
# Usage:   pwsh scripts/cargo-cooldown.ps1 name@version [name@version ...]
#          pwsh scripts/cargo-cooldown.ps1 -ManifestDir prototypes name@version ...
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(ValueFromRemainingArguments = $true)][string[]]$Specs,
    [int]$Days = 14,
    # The folder whose Cargo.lock to change. Defaults to the repository root.
    [string]$ManifestDir
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$now = [DateTime]::UtcNow
$headers = @{ 'User-Agent' = 'dependency-age-check/1.0' }

function ConvertTo-Utc($Value) {
    if ($Value -is [DateTime]) { return $Value.ToUniversalTime() }
    return [DateTimeOffset]::Parse($Value, [Globalization.CultureInfo]::InvariantCulture).UtcDateTime
}

# "1.2.3+build" -> "1.2.3"
function Get-BaseVersion([string]$Version) { ($Version -split '\+')[0] }

# Cargo treats 1.x.y as compatible with 1.a.b, and 0.x.y only with 0.x.b.
function Test-Compatible([string]$Candidate, [string]$Current) {
    $a = $Candidate -split '\.'
    $b = $Current -split '\.'
    if ($a[0] -ne $b[0]) { return $false }
    return ($b[0] -ne '0' -or $a[1] -eq $b[1])
}

$root = Split-Path $PSScriptRoot -Parent
if (-not $ManifestDir) { $ManifestDir = $root } elseif (-not [IO.Path]::IsPathRooted($ManifestDir)) { $ManifestDir = Join-Path $root $ManifestDir }
Push-Location $ManifestDir
try {
    foreach ($spec in $Specs) {
        $name, $current = $spec -split '@', 2
        $currentBase = Get-BaseVersion $current
        $doc = Invoke-RestMethod "https://crates.io/api/v1/crates/$name/versions?per_page=100" -Headers $headers -TimeoutSec 30
        Start-Sleep -Milliseconds 1000
        $candidates = $doc.versions | Where-Object {
            $base = Get-BaseVersion $_.num
            -not $_.yanked -and
            $base -notmatch '-' -and
            ($now - (ConvertTo-Utc $_.created_at)).TotalDays -ge $Days -and
            (Test-Compatible $base $currentBase) -and
            [version]$base -lt [version]$currentBase
        } | Sort-Object { [version](Get-BaseVersion $_.num) } -Descending

        $done = $false
        foreach ($candidate in ($candidates | Select-Object -First 6)) {
            # Windows PowerShell 5.1 turns stderr from a native command into an error under Stop.
            $ErrorActionPreference = 'Continue'
            cargo update --quiet --package "$name@$current" --precise $candidate.num 2>$null
            $ErrorActionPreference = 'Stop'
            if ($LASTEXITCODE -eq 0) {
                "$name $current -> $($candidate.num)"
                $done = $true
                break
            }
        }
        if (-not $done) { "$name $current -> KEPT (no compatible version that is $Days days old)" }
    }
}
finally {
    Pop-Location
}
