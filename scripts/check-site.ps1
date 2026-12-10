# Checks the website in site/ before it is deployed:
# - every page sets its background in the first lines of <head>, so it never flashes white;
# - every page has lang, a title, a description and one h1;
# - every link and file the pages use on the site itself exists;
# - no inline scripts and no http:// links, which the Content-Security-Policy would block;
# - the header and the footer are the same on every page.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts/check-site.ps1
$ErrorActionPreference = 'Stop'
$site = Join-Path (Split-Path $PSScriptRoot -Parent) 'site'
$problems = New-Object System.Collections.Generic.List[string]

function Resolve-SitePath([string]$url) {
    $path = ($url -split '[#?]')[0]
    if ($path -eq '') { return $null }
    $local = Join-Path $site ($path.TrimStart('/') -replace '/', '\')
    if ($path.EndsWith('/')) { $local = Join-Path $local 'index.html' }
    return $local
}

$pages = Get-ChildItem -LiteralPath $site -Recurse -Filter *.html
foreach ($page in $pages) {
    $name = $page.FullName.Substring($site.Length + 1)
    $html = [System.IO.File]::ReadAllText($page.FullName)
    $head = ($html -split '</head>')[0]
    $firstLines = ($head -split "`n" | Select-Object -First 6) -join "`n"
    if ($firstLines -notmatch '<style>html\{background:#e9e6df\}</style>') { $problems.Add("${name}: the background is not set at the top of <head>") }
    if ($html -notmatch '<html lang="en">') { $problems.Add("${name}: no lang") }
    if ($html -notmatch '<title>[^<]+</title>') { $problems.Add("${name}: no title") }
    if ($html -notmatch '<meta name="description" content="[^"]+">') { $problems.Add("${name}: no description") }
    if (([regex]::Matches($html, '<h1[ >]')).Count -ne 1) { $problems.Add("${name}: not exactly one h1") }
    if ($html -match '<script(?![^>]*\bsrc=)[^>]*>') { $problems.Add("${name}: an inline script") }
    if ($html -match '(href|src)="http://') { $problems.Add("${name}: an http:// link") }
    foreach ($m in [regex]::Matches($html, '(?:href|src)="(/[^"]*)"')) {
        $local = Resolve-SitePath $m.Groups[1].Value
        if ($local -and -not (Test-Path -LiteralPath $local)) { $problems.Add("${name}: broken link $($m.Groups[1].Value)") }
    }
    # Links to a part of a page need that part.
    foreach ($m in [regex]::Matches($html, 'href="(/[^"#]*)#([^"]+)"')) {
        $local = Resolve-SitePath $m.Groups[1].Value
        if ($local -and (Test-Path -LiteralPath $local)) {
            $target = [System.IO.File]::ReadAllText($local)
            if ($target -notmatch ('id="' + [regex]::Escape($m.Groups[2].Value) + '"')) { $problems.Add("${name}: no #$($m.Groups[2].Value) on $($m.Groups[1].Value)") }
        }
    }
}
# The header (apart from which link is current) and the footer are the same on every page.
$shared = @{}
foreach ($page in $pages) {
    $html = [System.IO.File]::ReadAllText($page.FullName)
    foreach ($part in 'header', 'footer') {
        $m = [regex]::Match($html, "(?s)<$part class=.*?</$part>")
        $text = $m.Value -replace ' aria-current="page"', ''
        if (-not $shared.ContainsKey($part)) { $shared[$part] = $text }
        elseif ($shared[$part] -ne $text) { $problems.Add("$($page.Name) in $($page.Directory.Name): its $part differs from the other pages") }
    }
}
$css = Join-Path $site 'assets\site.css'
foreach ($m in [regex]::Matches([System.IO.File]::ReadAllText($css), 'url\((/[^)]+)\)')) {
    if (-not (Test-Path -LiteralPath (Resolve-SitePath $m.Groups[1].Value))) { $problems.Add("site.css: missing $($m.Groups[1].Value)") }
}
$null = Get-Content -Raw -LiteralPath (Join-Path $site 'vercel.json') | ConvertFrom-Json

if ($problems.Count -gt 0) {
    $problems | ForEach-Object { Write-Host "  $_" }
    throw "$($problems.Count) problem(s) in site/"
}
"site/: $($pages.Count) pages checked, no problems"
