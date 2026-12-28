# Measures how fast browsers open, and how much memory and processor time they use with many tabs.
# Every browser opens the same pages in the same way, one after the other, with a new profile. The web
# changes from hour to hour, so only compare numbers from the same run. Takes about 5 minutes for each.
#   scripts\measure-speed.ps1 -Output try -Browsers @{ RustySearch = 'rustysearch.exe'; Brave = 'brave.exe' }
param(
    [Parameter(Mandatory)][Collections.IDictionary]$Browsers,
    [Parameter(Mandatory)][string]$Output,
    [int]$Tabs = 15,
    [int]$Openings = 5
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$start = 'http://127.0.0.1:9334/speed-start.html'
$pages = @(
    'https://en.wikipedia.org/wiki/Web_browser'
    'https://github.com/rust-lang/rust'
    'https://www.bbc.com/news'
    'https://www.theguardian.com/international'
    'https://developer.mozilla.org/en-US/docs/Web/JavaScript'
    'https://edition.cnn.com/'
    'https://www.youtube.com/watch?v=aqz-KE-bpKQ'
    'https://www.imdb.com/'
    'https://news.ycombinator.com/'
    'https://www.theverge.com/'
    'https://doc.rust-lang.org/std/vec/struct.Vec.html'
    'https://www.twitch.tv/directory'
    'https://arstechnica.com/'
    'https://www.ikea.com/us/en/'
    'https://www.openstreetmap.org/'
    'https://www.nasa.gov/'
    'https://stackoverflow.com/questions'
    'https://www.cbsnews.com/'
    'https://archive.org/'
    'https://weather.com/'
) | Select-Object -First $Tabs

Add-Type @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
public static class Shown {
    delegate bool Visit(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visit, IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out int value, int size);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, int message, IntPtr a, IntPtr b);
    // Asks every window of this process to close, as its close button does.
    public static void Close(int process) {
        EnumWindows((window, data) => {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == process && IsWindowVisible(window)) PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero);
            return true;
        }, IntPtr.Zero);
    }
    // Waits for a window of this process that people can see, and returns how long after `since` it came.
    public static double Wait(int process, string title, Stopwatch since, int limit) {
        while (since.ElapsedMilliseconds < limit) {
            bool found = false;
            EnumWindows((window, data) => {
                int owner, cloaked = 0;
                GetWindowThreadProcessId(window, out owner);
                if (owner != process || !IsWindowVisible(window)) return true;
                DwmGetWindowAttribute(window, 14, out cloaked, 4);
                var text = new StringBuilder(300);
                GetWindowText(window, text, 300);
                found = cloaked == 0 && text.Length > 0 && text.ToString().Contains(title);
                return !found;
            }, IntPtr.Zero);
            if (found) return since.Elapsed.TotalMilliseconds;
            Thread.Sleep(5);
        }
        throw new Exception("no window with the title '" + title + "' came");
    }
}
'@

# Everything about a browser's processes. The memory is what Task Manager shows.
function Get-Usage($Process) {
    $all = Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object IDProcess -ne 0
    $family = @{ [uint32]$Process.Id = $true }
    do {
        $before = $family.Count
        foreach ($one in $all) { if ($family[$one.CreatingProcessID]) { $family[$one.IDProcess] = $true } }
    } while ($family.Count -ne $before)
    $own = $all | Where-Object { $family[$_.IDProcess] }
    $processor = @{}
    foreach ($one in $own) { $processor[$one.IDProcess] = $one.PercentProcessorTime }
    [pscustomobject]@{
        Ids = @($own.IDProcess)
        Time = $own[0].Timestamp_Sys100NS
        Processor = $processor
        Memory = [math]::Round(($own | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB)
        Committed = [math]::Round(($own | Measure-Object PrivateBytes -Sum).Sum / 1MB)
        Parts = ($own | ForEach-Object { "$($_.Name) $([math]::Round($_.WorkingSetPrivate / 1MB))" }) -join ', '
        Itself = [math]::Round(($own | Where-Object IDProcess -eq $Process.Id).WorkingSetPrivate / 1MB)
    }
}
# In percent of the whole processor, as in Task Manager.
function Get-Load($Before, $After) {
    $used = 0
    foreach ($id in $After.Processor.Keys) { $used += $After.Processor[$id] - [uint64]$Before.Processor[$id] }
    [math]::Round(100 * $used / ($After.Time - $Before.Time) / [Environment]::ProcessorCount, 2)
}
function Get-Median($Values) { [math]::Round(($Values | Sort-Object)[[math]::Floor($Values.Count / 2)]) }

function Open-Browser($Browser, [string[]]$Arguments) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process $Browser.Program -PassThru -ArgumentList (@($Browser.Arguments) + $Arguments)
    $null = $process.Handle
    @{ Process = $process; Clock = $clock }
}
function Close-Browser($Opened) {
    $ids = (Get-Usage $Opened.Process).Ids
    [Shown]::Close($Opened.Process.Id)
    if (-not $Opened.Process.WaitForExit(15000)) { 'It had to be ended.' | Out-Host }
    Start-Sleep 2
    # Only processes that this script started.
    Get-Process -Id $ids -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep 1
}

$server = & "$PSScriptRoot/serve.ps1" -Log "$Output/server.txt"
$results = [Collections.ArrayList]@()
try {
    foreach ($name in $Browsers.Keys) {
        "== $name" | Out-Host
        $data = Join-Path $Output "data-$($name -replace '\W')"
        $browser = @{ Program = (Resolve-Path $Browsers[$name]).Path; Arguments = @() }
        $title = 'RustySearch'
        if ($browser.Program -match 'rustysearch') {
            $env:RUSTYSEARCH_DATA = $data
            $env:RUSTYSEARCH_INSTANCE = 'speed'
            New-Item -ItemType Directory -Force $data | Out-Null
            $settings = @{ welcomed = $true; auto_update = $false; restore_tabs = $false }
            if ($name -match 'low-end') { $settings.low_end = $true }
            Set-Content "$data\settings.json" ($settings | ConvertTo-Json)
            $browser.Arguments = @('--engine', 'webview2')
        }
        else {
            $title = ''
            $browser.Arguments = @("--user-data-dir=`"$data`"", '--no-first-run', '--no-default-browser-check')
        }

        # The first opening makes the profile and sets up the ad blocker. It does not count.
        $opened = Open-Browser $browser $start
        $null = [Shown]::Wait($opened.Process.Id, 'Speed start', $opened.Clock, 120000)
        Start-Sleep 30
        Close-Browser $opened

        $window = @(); $page = @()
        for ($round = 0; $round -lt $Openings; $round++) {
            $opened = Open-Browser $browser $start
            $window += [Shown]::Wait($opened.Process.Id, $title, $opened.Clock, 60000)
            $page += [Shown]::Wait($opened.Process.Id, 'Speed start', $opened.Clock, 60000)
            Start-Sleep 5
            if ($round -lt $Openings - 1) { Close-Browser $opened }
        }
        Start-Sleep 10
        $one = Get-Usage $opened.Process
        "With one tab: $($one.Parts)" | Out-Host

        # Each page comes to the front once, as if someone opened it to read it.
        $begin = $one
        foreach ($url in $pages) {
            $null = Start-Process $browser.Program -ArgumentList (@($browser.Arguments) + $url)
            Start-Sleep 4
        }
        $loaded = Get-Usage $opened.Process
        Start-Sleep 15
        $soon = Get-Usage $opened.Process
        Start-Sleep 30
        $soonAfter = Get-Usage $opened.Process
        # Nobody touches the browser for a while.
        Start-Sleep 90
        $later = Get-Usage $opened.Process
        Start-Sleep 30
        $laterAfter = Get-Usage $opened.Process
        Close-Browser $opened
        "At the end: $($laterAfter.Parts)" | Out-Host

        $null = $results.Add([pscustomobject][ordered]@{
            Browser = $name
            'Window ms' = Get-Median $window
            'Page ms' = Get-Median $page
            '1 tab MB' = $one.Memory
            'Processor s to open tabs' = [math]::Round((Get-Load $begin $loaded) / 100 * [Environment]::ProcessorCount * ($loaded.Time - $begin.Time) / 1e7, 1)
            'Tabs MB' = $soonAfter.Memory
            'Tabs committed MB' = $soonAfter.Committed
            'Tabs %' = Get-Load $soon $soonAfter
            '3 min MB' = $laterAfter.Memory
            '3 min committed MB' = $laterAfter.Committed
            '3 min %' = Get-Load $later $laterAfter
            'Itself MB' = $laterAfter.Itself
            Processes = $laterAfter.Ids.Count
        })
        $results[-1] | Format-List | Out-Host
        Remove-Item Env:RUSTYSEARCH_DATA, Env:RUSTYSEARCH_INSTANCE -ErrorAction SilentlyContinue
        Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
    }
}
finally { $server.Kill() }
$results | ConvertTo-Json | Set-Content "$Output\speed.json"

# A table for people, with a column for each browser.
$lines = @("| $($pages.Count) tabs | $($results.Browser -join ' | ') |", "| --- |$(' ---: |' * $results.Count)")
foreach ($field in $results[0].PSObject.Properties.Name | Select-Object -Skip 1) {
    $lines += "| $field | $(($results | ForEach-Object { $_.$field }) -join ' | ') |"
}
$lines | Set-Content "$Output\speed.md"
$lines
