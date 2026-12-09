# Measures Seismo builds against the performance budget: time to first frame, memory,
# CPU while idle, and file size.
#
# Usage:   pwsh scripts/bench.ps1 -Exe path\to\a.exe [path\to\b.exe ...] [-Runs 10] [-IdleSeconds 30]
#          [-Markdown results.md]
#
# Notes on what is measured, all from process creation:
# - "Shown": Windows lists a visible main window.
# - "Drew": the app's own content shows the paper-grey background, read with PrintWindow.
#   This is the number the 200 ms budget is judged on.
# - "On screen": the screen shows it. This adds the Windows 11 window-opening animation,
#   about 100 to 150 ms, which every app gets, even an empty window.
# - "First run" and "Median": the end of the first frame as the app reports it through
#   SEISMO_BENCH_OUT. The Slint software renderer cannot report it, so Seismo leaves it empty.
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

# Seismo runs as one copy per session: a running Seismo (for example in the notification
# area) would take each start over, and nothing would be measured.
foreach ($path in $Exe) {
    $base = [IO.Path]::GetFileNameWithoutExtension($path)
    if (Get-Process -Name $base -ErrorAction SilentlyContinue) {
        throw "$base is already running. Quit it (right-click its icon in the notification area, Quit Seismo) and run the benchmark again."
    }
}
# Record into a fresh folder, so the measurement does not depend on, or add to, the real
# history. Set SEISMO_HISTORY_DIR yourself to measure with an existing history.
if (-not $env:SEISMO_HISTORY_DIR) {
    $env:SEISMO_HISTORY_DIR = Join-Path ([IO.Path]::GetTempPath()) "seismo-bench-history"
    Remove-Item -Recurse -Force $env:SEISMO_HISTORY_DIR -ErrorAction SilentlyContinue
    $benchHistory = $true
}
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
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleBitmap(IntPtr dc, int w, int h);
    [DllImport("gdi32.dll")] public static extern IntPtr SelectObject(IntPtr dc, IntPtr obj);
    [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr obj);
    [DllImport("gdi32.dll")] public static extern bool DeleteDC(IntPtr dc);
    static bool IsPaper(uint c) {
        int r = (int)(c & 0xff), g = (int)((c >> 8) & 0xff), b = (int)((c >> 16) & 0xff);
        // Light mode paper (#e9e6df) or dark mode paper (#1c1f22).
        bool light = Math.Abs(r - 0xe9) < 6 && Math.Abs(g - 0xe6) < 6 && Math.Abs(b - 0xdf) < 6;
        bool dark = Math.Abs(r - 0x1c) < 6 && Math.Abs(g - 0x1f) < 6 && Math.Abs(b - 0x22) < 6;
        return light || dark;
    }
    // What the screen shows, including the Windows window-opening animation.
    public static bool ShowsPaper(IntPtr hwnd) {
        POINT p = new POINT { X = 8, Y = 8 };
        if (!ClientToScreen(hwnd, ref p)) return false;
        IntPtr dc = GetDC(IntPtr.Zero);
        uint c = GetPixel(dc, p.X, p.Y);
        ReleaseDC(IntPtr.Zero, dc);
        return IsPaper(c);
    }
    // What the app itself has drawn, read with PrintWindow; not delayed by the animation.
    public static bool DrewPaper(IntPtr hwnd) {
        IntPtr screen = GetDC(IntPtr.Zero);
        IntPtr mem = CreateCompatibleDC(screen);
        IntPtr bmp = CreateCompatibleBitmap(screen, 16, 16);
        IntPtr old = SelectObject(mem, bmp);
        // PW_CLIENTONLY | PW_RENDERFULLCONTENT; the bitmap keeps only the top-left corner.
        bool ok = PrintWindow(hwnd, mem, 3);
        uint c = GetPixel(mem, 8, 8);
        SelectObject(mem, old); DeleteObject(bmp); DeleteDC(mem); ReleaseDC(IntPtr.Zero, screen);
        return ok && IsPaper(c);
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
    $drew = @()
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
            # on every check. "Drew" is when the app's own content shows the paper; "on screen"
            # is when the screen does, after Windows' window-opening animation.
            $drewAt = $null; $screenAt = $null
            while ($sw.ElapsedMilliseconds -lt 15000 -and ($null -eq $drewAt -or $null -eq $screenAt)) {
                $p.Refresh()
                $h = $p.MainWindowHandle
                if ($null -eq $drewAt -and [BenchScreen]::DrewPaper($h)) { $drewAt = ([DateTime]::Now - $p.StartTime).TotalMilliseconds }
                if ($null -eq $screenAt -and [BenchScreen]::ShowsPaper($h)) { $screenAt = ([DateTime]::Now - $p.StartTime).TotalMilliseconds }
                Start-Sleep -Milliseconds 2
            }
            $drew += if ($null -eq $drewAt) { [double]::NaN } else { $drewAt }
            $painted += if ($null -eq $screenAt) { [double]::NaN } else { $screenAt }
            $times += Wait-FirstFrame $tmp
        }
        finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(5000) | Out-Null }
        Start-Sleep -Milliseconds 400
    }
    Write-Host ("   first frame (self-reported): first run {0:N0} ms, median {1:N0} ms, min {2:N0}, max {3:N0}" -f $times[0], (Get-Median $times), ($times | Measure-Object -Minimum).Minimum, ($times | Measure-Object -Maximum).Maximum)
    Write-Host ("   window shown (external):     first run {0:N0} ms, median {1:N0} ms" -f $shown[0], (Get-Median $shown))
    Write-Host ("   app drew (PrintWindow):      first run {0:N0} ms, median {1:N0} ms" -f $drew[0], (Get-Median $drew))
    Write-Host ("   on screen (external):        first run {0:N0} ms, median {1:N0} ms" -f $painted[0], (Get-Median $painted))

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
            'Drew (ms)'       = [math]::Round((Get-Median $drew))
            'On screen (ms)'  = [math]::Round((Get-Median $painted))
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
if ($benchHistory) {
    Remove-Item -Recurse -Force $env:SEISMO_HISTORY_DIR -ErrorAction SilentlyContinue
    Remove-Item Env:SEISMO_HISTORY_DIR
}
