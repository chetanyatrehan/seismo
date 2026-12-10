# Writes THIRD-PARTY-NOTICES.txt: the licenses of everything compiled into seismo.exe.
#
# That is every crate seismo-app depends on for Windows x64 through normal dependencies,
# without build scripts' and tests' dependencies and without procedural macros (they run
# in the compiler and leave no code in the exe), plus the Rust standard library. Each
# crate's own license files are copied unchanged; a text shared by several crates is
# printed once and the others point to it.
#
# Usage:   powershell -ExecutionPolicy Bypass -File scripts/third-party-notices.ps1 -Out path
# Crates published without license files get them from scripts/notices/<owner>-<repo>/,
# copied from their repository. The script fails if a crate has no license file in either
# place, so a new dependency cannot slip through without its notice.
param(
    [Parameter(Mandatory)][string]$Out,
    [string]$Target = 'x86_64-pc-windows-msvc'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

Push-Location $root
try {
    # cargo tree gives the crates actually built into the exe, with the resolver's features.
    # (cargo metadata resolves features for every kind of dependency at once, so it lists
    # optional crates that are never built, such as other Slint renderers.)
    $tree = cargo tree --locked -p seismo-app --target $Target -e normal,no-proc-macro --prefix none -f '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
    $json = cargo metadata --format-version 1 --locked --filter-platform $Target
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
    $sysroot = (rustc --print sysroot).Trim()
} finally {
    Pop-Location
}
# Windows PowerShell 5.1 limits ConvertFrom-Json to 2 MB; the serializer it wraps does not.
if ($PSVersionTable.PSVersion.Major -lt 6) {
    Add-Type -AssemblyName System.Web.Extensions
    $serializer = New-Object System.Web.Script.Serialization.JavaScriptSerializer
    $serializer.MaxJsonLength = [int]::MaxValue
    $meta = $serializer.DeserializeObject(($json -join "`n"))
    function Get-Field($object, [string]$name) { if ($object.ContainsKey($name)) { $object[$name] } else { $null } }
} else {
    $meta = ($json -join "`n") | ConvertFrom-Json
    function Get-Field($object, [string]$name) { $object.$name }
}

# Registry crates by "name version", for their folders, licenses and repositories.
$packages = @{}
foreach ($p in (Get-Field $meta 'packages')) {
    if ($null -ne (Get-Field $p 'source')) {
        $packages["$(Get-Field $p 'name') $(Get-Field $p 'version')"] = $p
    }
}
$app = (Get-Field $meta 'packages') | Where-Object { (Get-Field $_ 'name') -eq 'seismo-app' } | Select-Object -First 1
if (-not $app) { throw 'seismo-app not found in cargo metadata' }

# Lines look like "name v1.2.3", "name v1.2.3 (*)" or, for Seismo's own crates,
# "name v1.2.3 (D:\path)". Seismo's own crates are covered by Seismo's license.
$keys = @{}
foreach ($line in $tree) {
    if ($line -match '^(\S+) v(\S+)') {
        $key = "$($Matches[1]) $($Matches[2])"
        if ($packages.ContainsKey($key)) { $keys[$key] = $true }
    }
}
$crates = $keys.Keys | ForEach-Object { $packages[$_] } |
    Sort-Object { (Get-Field $_ 'name') }, { (Get-Field $_ 'version') }

$licensePattern = '^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)'
function Get-LicenseFiles($package) {
    $dir = Split-Path (Get-Field $package 'manifest_path') -Parent
    $files = @(Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match $licensePattern })
    foreach ($sub in 'LICENSES', 'licenses') {
        $path = Join-Path $dir $sub
        if (Test-Path -LiteralPath $path -PathType Container) {
            $files += @(Get-ChildItem -LiteralPath $path -File)
        }
    }
    $named = Get-Field $package 'license_file'
    if ($named) {
        $path = Join-Path $dir $named
        if ((Test-Path -LiteralPath $path) -and -not ($files | Where-Object { $_.FullName -eq (Resolve-Path -LiteralPath $path).Path })) {
            $files += Get-Item -LiteralPath $path
        }
    }
    $files = @($files | Sort-Object FullName -Unique)
    if ($files.Count -eq 0) {
        # Not in the package: look for the repository's files kept in scripts/notices.
        $repo = Get-Field $package 'repository'
        if ($repo -match 'github\.com/([^/]+)/([^/.]+)') {
            $kept = Join-Path $PSScriptRoot "notices\$($Matches[1])-$($Matches[2])"
            if (Test-Path -LiteralPath $kept -PathType Container) {
                $files = @(Get-ChildItem -LiteralPath $kept -File | Sort-Object Name)
                $script:fromRepository[(Get-Field $package 'name')] = $true
            }
        }
    }
    $files
}
$script:fromRepository = @{}

function Get-Normalized([string]$text) { ($text -replace '\s+', ' ').Trim() }

$version = (Get-Field $app 'version')
$sb = New-Object System.Text.StringBuilder
$rule = '=' * 78
[void]$sb.AppendLine("Seismo ${version}: third-party notices")
[void]$sb.AppendLine($rule)
[void]$sb.AppendLine('')
[void]$sb.AppendLine('Seismo is open source under the MIT License (see LICENSE.txt). seismo.exe also')
[void]$sb.AppendLine('contains the open source software listed below, each under its own license. The')
[void]$sb.AppendLine('license texts follow the list, copied unchanged from each project.')
[void]$sb.AppendLine('')
[void]$sb.AppendLine('The user interface uses Slint (https://slint.dev) under the Slint Royalty-free')
[void]$sb.AppendLine('Desktop, Mobile, and Web Applications License 2.0; its text is in the Slint')
[void]$sb.AppendLine('crates'' license files below. The line icons come from iconfx')
[void]$sb.AppendLine('(https://github.com/chetanyatrehan/iconfx, MIT License, by the author of Seismo).')
[void]$sb.AppendLine('')
[void]$sb.AppendLine("Crates ($(@($crates).Count), name, version and license):")
[void]$sb.AppendLine('')
foreach ($c in $crates) {
    [void]$sb.AppendLine(('  {0} {1}  ({2})' -f (Get-Field $c 'name'), (Get-Field $c 'version'), (Get-Field $c 'license')))
}
[void]$sb.AppendLine('  The Rust Standard Library  (MIT OR Apache-2.0)')
[void]$sb.AppendLine('')

$printed = @{}
$missing = @()
foreach ($c in $crates) {
    $name = Get-Field $c 'name'
    $ver = Get-Field $c 'version'
    $files = @(Get-LicenseFiles $c)
    if ($files.Count -eq 0) { $missing += "$name $ver ($(Get-Field $c 'license'))"; continue }
    [void]$sb.AppendLine($rule)
    [void]$sb.AppendLine("$name $ver")
    [void]$sb.AppendLine("License: $(Get-Field $c 'license')")
    $repo = Get-Field $c 'repository'
    if ($repo) { [void]$sb.AppendLine("Source: $repo") }
    if ($script:fromRepository.ContainsKey($name)) {
        [void]$sb.AppendLine('(The crate is published without its license files; these are from its repository.)')
    }
    [void]$sb.AppendLine($rule)
    foreach ($f in $files) {
        $text = [System.IO.File]::ReadAllText($f.FullName).Trim()
        $key = Get-Normalized $text
        [void]$sb.AppendLine('')
        if ($printed.ContainsKey($key)) {
            [void]$sb.AppendLine("$($f.Name): the same text as $($printed[$key]) above.")
        } else {
            $printed[$key] = "$($f.Name) of $name $ver"
            [void]$sb.AppendLine("--- $($f.Name) ---")
            [void]$sb.AppendLine('')
            [void]$sb.AppendLine(($text -replace "`r`n", "`n"))
        }
    }
    [void]$sb.AppendLine('')
}
if ($missing.Count -gt 0) {
    throw "These crates ship no license file; add their notice by hand before releasing:`n  $($missing -join "`n  ")"
}

# The Rust standard library, from the toolchain that built Seismo.
$doc = Join-Path $sysroot 'share\doc\rust'
$copyright = Join-Path $doc 'COPYRIGHT-library.html'
if (-not (Test-Path -LiteralPath $copyright)) { throw "Not found: $copyright (it comes with the Rust toolchain)" }
$html = [System.IO.File]::ReadAllText($copyright)
# The page repeats the same few license texts for every dependency of the standard
# library; keep each text once, like the crates above.
$script:section = 'the standard library'
$script:seenPre = @{}
$html = [regex]::Replace($html, '(?s)<h3[^>]*>(.*?)</h3>|<pre>(.*?)</pre>', {
    param($m)
    if ($m.Groups[1].Success) {
        $script:section = [System.Net.WebUtility]::HtmlDecode(($m.Groups[1].Value -replace '<[^>]+>', '')).Trim()
        return $m.Value
    }
    $key = Get-Normalized ([System.Net.WebUtility]::HtmlDecode($m.Groups[2].Value))
    if ($script:seenPre.ContainsKey($key)) {
        return "<p>(The same text as for $($script:seenPre[$key]) above.)</p>"
    }
    $script:seenPre[$key] = $script:section
    return $m.Value
})
$html = $html -replace '(?s)<head>.*?</head>', '' -replace '(?i)<(br|/p|/h[1-6]|/li|/tr|/pre)[^>]*>', "`n" -replace '<[^>]+>', ''
$plain = [System.Net.WebUtility]::HtmlDecode($html) -replace "[ `t]+`n", "`n" -replace "`n{3,}", "`n`n"
[void]$sb.AppendLine($rule)
[void]$sb.AppendLine('The Rust Standard Library')
[void]$sb.AppendLine('License: MIT OR Apache-2.0, with the notices below')
[void]$sb.AppendLine('Source: https://github.com/rust-lang/rust')
[void]$sb.AppendLine($rule)
[void]$sb.AppendLine('')
[void]$sb.AppendLine($plain.Trim())
foreach ($name in 'MIT.txt', 'Apache-2.0.txt') {
    $text = [System.IO.File]::ReadAllText((Join-Path $doc "licenses\$name")).Trim()
    $key = Get-Normalized $text
    [void]$sb.AppendLine('')
    if ($printed.ContainsKey($key)) {
        [void]$sb.AppendLine("${name}: the same text as $($printed[$key]) above.")
    } else {
        [void]$sb.AppendLine("--- $name ---")
        [void]$sb.AppendLine('')
        [void]$sb.AppendLine(($text -replace "`r`n", "`n"))
    }
}

$text = $sb.ToString() -replace "`r`n", "`n" -replace "`n", "`r`n"
$dir = Split-Path $Out -Parent
if ($dir) { New-Item -ItemType Directory -Force $dir | Out-Null }
[System.IO.File]::WriteAllText($Out, $text, (New-Object System.Text.UTF8Encoding $false))
"Wrote ${Out}: $(@($crates).Count) crates and the Rust standard library, $([math]::Round((Get-Item $Out).Length / 1KB)) KB"
