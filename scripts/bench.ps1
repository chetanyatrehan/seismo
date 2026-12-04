# Measures Seismo builds against the performance budget: time to first frame, memory,
# CPU while idle, and file size. The app (or an M0 prototype) writes its time to first
# frame to the file named by SEISMO_BENCH_OUT.
#
# Usage:   pwsh scripts/bench.ps1 -Exe path\to\a.exe [path\to\b.exe ...] [-Runs 10] [-IdleSeconds 30]
#          [-Markdown results.md]
#
# Notes on what is measured:
# - "First run" and "Median" are from process creation to the end of the first frame, as the
#   app itself reports it. Some renderers cannot report the end of a frame; such a build reports
#   when its event loop starts, which is earlier. "Shown" is measured from outside, the same way
#   for every build: process creation until Windows lists a visible main window. "Painted" is
#   also measured from outside: until the screen shows the paper-grey background inside the
#   window. This is the number the 200 ms budget is judged on.
# - Windows keeps recently used files in memory, so every run after the first is a warm start.
#   A true cold start (after a reboot) is measured by hand.
# - Idle CPU is the process's CPU time over the idle window, as a share of all logical CPUs,
#   with the window open and updating once per second.
# - Memory is read after the idle window: "Private working set" is the number Task Manager
#   shows in its Memory column.
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory = $true)][string[]]$Exe,
    [int]$Runs = 10,
    [int]$IdleSeconds = 30,
    [string]$Markdown
)
$ErrorActionPreference = 'Stop'
$cores = [Environment]::ProcessorCount
# Reads screen pixels to see when the window shows the paper background, which every
# Seismo screen starts with. The script is DPI aware so pixel positions are exact.
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class BenchScreen {
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref POINT p);
    [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")] public static extern uint GetPixel(IntPtr dc, int x, int y);
    public static bool ShowsPaper(IntPtr hwnd) {
        POINT p = new POINT { X = 8, Y = 8 };
        if (!ClientToScreen(hwnd, ref p)) return false;
        IntPtr dc = GetDC(IntPtr.Zero);
        uint c = GetPixel(dc, p.X, p.Y);
        ReleaseDC(IntPtr.Zero, dc);
        int r = (int)(c & 0xff), g = (int)((c >> 8) & 0xff), b = (int)((c >> 16) & 0xff);
        return Math.Abs(r - 0xe9) < 6 && Math.Abs(g - 0xe6) < 6 && Math.Abs(b - 0xdf) < 6;
    }
}
'@
[BenchScreen]::SetProcessDPIAware() | Out-Null
# `powershell -File` passes "a.exe,b.exe" as one string.
$Exe = @($Exe | ForEach-Object { $_ -split ',' } | Where-Object { $_ })

function Get-Median([double[]]$Values) {
    $sorted = $Values | Sort-Object
    $n = $sorted.Count
    if ($n % 2) { return $sorted[($n - 1) / 2] }
    return ($sorted[$n / 2 - 1] + $sorted[$n / 2]) / 2
}

function Start-Measured([string]$Path, [string]$OutFile) {
    if (Test-Path $OutFile) { Remove-Item $OutFile }
    $env:SEISMO_BENCH_OUT = $OutFile
    try { return Start-Process -FilePath $Path -PassThru }
    finally { Remove-Item Env:SEISMO_BENCH_OUT }
}

# Returns NaN when the build does not report its first frame (the Slint software renderer
# cannot); the external "Painted" time is then the only start-up number.
function Wait-FirstFrame([string]$OutFile, [int]$TimeoutMs = 2000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if (Test-Path $OutFile) {
            $text = (Get-Content $OutFile -Raw)
            if ($text -and $text.Trim()) { return [double]::Parse($text.Trim().Split("`n")[0], [Globalization.CultureInfo]::InvariantCulture) }
        }
        Start-Sleep -Milliseconds 20
    }
    return [double]::NaN
}

$results = @()
foreach ($path in $Exe) {
    $item = Get-Item $path
    $name = $item.BaseName
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "seismo-bench-$name.txt"
    Write-Host "== $name"

    # Start-up: repeated starts, each closed once its first frame is reported. "Window shown"
    # is measured from outside the app, the same way for every build: from process creation
    # until Windows reports a visible main window.
    $times = @()
    $shown = @()
    $painted = @()
    for ($i = 1; $i -le $Runs; $i++) {
        $p = Start-Measured $item.FullName $tmp
        try {
            $sw = [Diagnostics.Stopwatch]::StartNew()
            while ($sw.ElapsedMilliseconds -lt 15000) {
                $p.Refresh()
                if ($p.MainWindowHandle -ne [IntPtr]::Zero) { $shown += ([DateTime]::Now - $p.StartTime).TotalMilliseconds; break }
                Start-Sleep -Milliseconds 2
            }
            # Some toolkits create helper windows first, so the main window is looked up again
            # on every check.
            while ($sw.ElapsedMilliseconds -lt 15000) {
                $p.Refresh()
                if ([BenchScreen]::ShowsPaper($p.MainWindowHandle)) { $painted += ([DateTime]::Now - $p.StartTime).TotalMilliseconds; break }
                Start-Sleep -Milliseconds 2
            }
            if ($painted.Count -lt $i) { $painted += [double]::NaN }
            $times += Wait-FirstFrame $tmp
        }
        finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(5000) | Out-Null }
        Start-Sleep -Milliseconds 400
    }
    Write-Host ("   first frame (self-reported): first run {0:N0} ms, median {1:N0} ms, min {2:N0}, max {3:N0}" -f $times[0], (Get-Median $times), ($times | Measure-Object -Minimum).Minimum, ($times | Measure-Object -Maximum).Maximum)
    Write-Host ("   window shown (external):     first run {0:N0} ms, median {1:N0} ms" -f $shown[0], (Get-Median $shown))
    Write-Host ("   painted (external):          first run {0:N0} ms, median {1:N0} ms" -f $painted[0], (Get-Median $painted))

    # Steady state: one instance left open, then idle CPU and memory.
    $p = Start-Measured $item.FullName $tmp
    try {
        Wait-FirstFrame $tmp | Out-Null
        Start-Sleep -Seconds 5
        $p.Refresh()
        $cpu0 = $p.TotalProcessorTime
        $sw = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds $IdleSeconds
        $p.Refresh()
        $cpuShare = ($p.TotalProcessorTime - $cpu0).TotalMilliseconds / $sw.Elapsed.TotalMilliseconds / $cores * 100
        $instance = (Get-Counter '\Process(*)\ID Process' -ErrorAction SilentlyContinue).CounterSamples |
            Where-Object { $_.CookedValue -eq $p.Id } | Select-Object -First 1 -ExpandProperty InstanceName
        $privateWs = if ($instance) { (Get-Counter "\Process($instance)\Working Set - Private").CounterSamples[0].CookedValue / 1MB } else { [double]::NaN }
        $row = [pscustomobject]@{
            Build             = $name
            'Size (KB)'       = [math]::Round($item.Length / 1KB)
            'First run (ms)'  = [math]::Round($times[0])
            'Median (ms)'     = [math]::Round((Get-Median $times))
            'Shown (ms)'      = [math]::Round((Get-Median $shown))
            'Painted (ms)'    = [math]::Round((Get-Median $painted))
            'Private WS (MB)' = [math]::Round($privateWs, 1)
            'Working set (MB)' = [math]::Round($p.WorkingSet64 / 1MB, 1)
            'Commit (MB)'     = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
            'Idle CPU (%)'    = [math]::Round($cpuShare, 2)
            Threads           = $p.Threads.Count
        }
        $results += $row
        Write-Host ("   memory: private WS {0} MB, working set {1} MB, commit {2} MB; idle CPU {3}% of {4} logical CPUs" -f $row.'Private WS (MB)', $row.'Working set (MB)', $row.'Commit (MB)', $row.'Idle CPU (%)', $cores)
    }
    finally {
        Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        if (Test-Path $tmp) { Remove-Item $tmp }
    }
}

$results | Format-Table -AutoSize | Out-String -Width 200
if ($Markdown) {
    $cols = $results[0].PSObject.Properties.Name
    $lines = @('| ' + ($cols -join ' | ') + ' |', '| ' + (($cols | ForEach-Object { '---' }) -join ' | ') + ' |')
    foreach ($r in $results) { $lines += '| ' + (($cols | ForEach-Object { $r.$_ }) -join ' | ') + ' |' }
    Set-Content -Path $Markdown -Value $lines -Encoding utf8
}
