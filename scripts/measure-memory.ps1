# Measures the memory a browser uses while someone reads a few pages, a while after that, and while its
# window is minimised. Every variant opens the same pages with a new profile, one after the other. The web
# changes from hour to hour, so only compare numbers from the same run. Takes about 13 minutes for each.
#   scripts\measure-memory.ps1 -Output try -Variants @{ New = @{ Program = 'rustysearch.exe' } }
# A variant can also have Settings, for settings.json, and Environment, for environment variables.
param(
    [Parameter(Mandatory)][Collections.IDictionary]$Variants,
    [Parameter(Mandatory)][string]$Output,
    # The page in front stands still 5 minutes after its window was minimised.
    [int]$MinimizedSeconds = 330
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$pages = @(
    'https://www.bbc.com/news'
    'https://github.com/rust-lang/rust'
    'https://www.theguardian.com/international'
    'https://en.wikipedia.org/wiki/Memory_management'
    'https://www.imdb.com/'
    'https://arstechnica.com/'
    'https://developer.mozilla.org/en-US/docs/Web/JavaScript'
    'https://en.wikipedia.org/wiki/Web_browser'
)
. "$PSScriptRoot/shown.ps1"
Add-Type -Namespace Native -Name Windows -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how); [DllImport("user32.dll")] public static extern void mouse_event(int flags, int x, int y, int data, IntPtr extra);'

# The memory is what Task Manager shows, added up for each kind of process.
function Get-Memory($Process) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CommandLine
    $family = @{ [uint32]$Process.Id = 'itself' }
    do {
        $before = $family.Count
        foreach ($one in $all) {
            if ($family[$one.ParentProcessId] -and -not $family[$one.ProcessId]) {
                $family[$one.ProcessId] = if ($one.CommandLine -match '--type=(\S+)') { $Matches[1] } else { 'browser' }
                if ($one.CommandLine -match '--utility-sub-type=(\w+)') { $family[$one.ProcessId] = $Matches[1] }
                if ($one.CommandLine -match '--extension-process') { $family[$one.ProcessId] = 'extension' }
            }
        }
    } while ($family.Count -ne $before)
    $own = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate, PrivateBytes | Where-Object { $family[$_.IDProcess] }
    $kinds = $own | Group-Object { $family[$_.IDProcess] } | ForEach-Object {
        "$($_.Name) $($_.Count)x $([math]::Round(($_.Group | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB))"
    }
    [pscustomobject]@{
        Ids = @($own.IDProcess)
        Used = [math]::Round(($own | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB)
        Committed = [math]::Round(($own | Measure-Object PrivateBytes -Sum).Sum / 1MB)
        Kinds = $kinds -join ', '
    }
}

$results = [Collections.ArrayList]@()
foreach ($name in $Variants.Keys) {
    "== $name" | Out-Host
    $variant = $Variants[$name]
    $program = (Resolve-Path $variant.Program).Path
    $data = Join-Path $Output "data-$($name -replace '\W')"
    New-Item -ItemType Directory -Force $data | Out-Null
    $settings = @{ welcomed = $true; auto_update = $false; restore_tabs = $false; default_warning = $false }
    if ($variant.Settings) { $variant.Settings.GetEnumerator() | ForEach-Object { $settings[$_.Key] = $_.Value } }
    Set-Content "$data\settings.json" ($settings | ConvertTo-Json)
    $environment = @{ RUSTYSEARCH_DATA = $data; RUSTYSEARCH_INSTANCE = 'memory'; RUST_LOG = 'info,rustysearch=debug' }
    if ($variant.Environment) { $variant.Environment.GetEnumerator() | ForEach-Object { $environment[$_.Key] = $_.Value } }
    $environment.GetEnumerator() | ForEach-Object { Set-Item "Env:$($_.Key)" $_.Value }
    $browser = $null
    $ids = @()
    try {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $browser = Start-Process $program -PassThru -ArgumentList '--engine', 'webview2', 'https://example.com/' -RedirectStandardError "$data-log.txt"
        $null = $browser.Handle
        $null = [Shown]::Wait($browser.Id, 'Example Domain', $clock, 120000)
        # The ad blocker's own process ends after half a minute without work.
        Start-Sleep 50
        $one = Get-Memory $browser
        "One simple page: $($one.Used) MB: $($one.Kinds)" | Out-Host

        $reading = @()
        foreach ($url in $pages) {
            $null = Start-Process $program -ArgumentList '--engine', 'webview2', $url -Wait
            foreach ($look in 1..3) { Start-Sleep 4; $reading += (Get-Memory $browser).Used }
        }
        "While reading: $($reading -join ' ')" | Out-Host
        # The page in front rests after 3 minutes, and RustySearch looks every 30 seconds.
        Start-Sleep 220
        $left = Get-Memory $browser
        "Left alone: $($left.Used) MB: $($left.Kinds)" | Out-Host

        # Someone comes back.
        $null = (New-Object -ComObject WScript.Shell).AppActivate($browser.Id)
        [Native.Windows]::mouse_event(1, 5, 5, 0, [IntPtr]::Zero)
        Start-Sleep 10
        $back = Get-Memory $browser
        "Used again: $($back.Used) MB: $($back.Kinds)" | Out-Host
        $rests = @(Select-String -Path "$data-log.txt" -Pattern 'rests: (\w+)' | ForEach-Object { $_.Matches[0].Groups[1].Value })
        if ($rests -and $rests[-1] -ne 'false') { throw 'the page still rests when someone is back' }

        $browser.Refresh()
        $null = [Native.Windows]::ShowWindow($browser.MainWindowHandle, 6)
        Start-Sleep 20
        $minimized = Get-Memory $browser
        Start-Sleep ($MinimizedSeconds - 20)
        $idle = Get-Memory $browser
        "Minimised: $($minimized.Used), later $($idle.Used) MB: $($idle.Kinds)" | Out-Host
        $ids = $idle.Ids
        $null = $results.Add([pscustomobject][ordered]@{
            Variant = $name
            'One simple page' = $one.Used
            'Reading, average' = [math]::Round(($reading | Measure-Object -Average).Average)
            'Reading, highest' = ($reading | Measure-Object -Maximum).Maximum
            'Left alone' = $left.Used
            'Used again' = $back.Used
            'Minimised' = $minimized.Used
            'Minimised for a while' = $idle.Used
            'Committed at the end' = $idle.Committed
        })
    }
    finally {
        if ($browser -and -not $browser.HasExited) {
            [Shown]::Close($browser.Id)
            if (-not $browser.WaitForExit(15000)) { $browser.Kill() }
        }
        Start-Sleep 2
        # Only processes that this script started.
        if ($ids) { Get-Process -Id $ids -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue }
        $environment.Keys | ForEach-Object { Remove-Item "Env:$_" }
        Select-String -Path "$data-log.txt" -Pattern 'stands still', 'could not', 'rests' | ForEach-Object Line | Out-Host
        Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$results | ConvertTo-Json | Set-Content "$Output\memory.json"
$lines = @("| MB | $($results.Variant -join ' | ') |", "| --- |$(' ---: |' * $results.Count)")
foreach ($field in $results[0].PSObject.Properties.Name | Select-Object -Skip 1) {
    $lines += "| $field | $(($results | ForEach-Object { $_.$field }) -join ' | ') |"
}
$lines | Set-Content "$Output\memory.md"
$lines
