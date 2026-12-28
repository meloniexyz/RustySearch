# Measures how long browsers take from starting to the first page, and what RustySearch spends that
# time on. Nothing may cover their windows. They take turns, so that a machine that gets slower or faster is fair to all of them.
#   scripts\measure-opening.ps1 -Output try -Browsers @{ RustySearch = 'rustysearch.exe'; Brave = 'brave.exe' }
param(
    [Parameter(Mandatory)][Collections.IDictionary]$Browsers,
    [Parameter(Mandatory)][string]$Output,
    [int]$Openings = 15
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
. "$PSScriptRoot/shown.ps1"
$start = 'http://127.0.0.1:9334/speed-start.html'
function Get-Median($Values) { [math]::Round(@($Values | Sort-Object)[[math]::Floor(@($Values).Count / 2)]) }

$all = @(foreach ($name in $Browsers.Keys) {
    $short = $name -replace '\W'
    $data = "$Output\data-$short"
    New-Item -ItemType Directory -Force $data | Out-Null
    $own = $Browsers[$name] -match 'rustysearch'
    if ($own) {
        Set-Content "$data\settings.json" '{"welcomed":true,"auto_update":false,"restore_tabs":false}'
        $arguments = '--engine', 'webview2', $start
    }
    else { $arguments = "--user-data-dir=`"$data`"", '--no-first-run', '--no-default-browser-check', $start }
    @{
        Name = $name; Program = (Resolve-Path $Browsers[$name]).Path; Own = $own; Data = $data; Log = "$Output\$short.txt"
        Arguments = $arguments; Window = @(); Page = @(); Steps = [ordered]@{}; Process = $null
    }
})

function Open-Browser($Browser) {
    $env:RUSTYSEARCH_DATA = $Browser.Data
    $env:RUSTYSEARCH_INSTANCE = "opening-$($Browser.Name -replace '\W')"
    $env:RUST_LOG = 'info'
    $log = @{}
    if ($Browser.Own) { $log.RedirectStandardError = $Browser.Log }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $Browser.Process = Start-Process $Browser.Program -PassThru -ArgumentList $Browser.Arguments @log
    $null = $Browser.Process.Handle
    $title = if ($Browser.Own) { 'RustySearch' } else { '' }
    [Shown]::Wait($Browser.Process.Id, $title, $clock, 60000)
    [Shown]::WaitForColor($Browser.Process.Id, 0x40800a, $clock, 60000)
}
function Close-Browser($Browser) {
    # A browser that is still busy with its first opening can miss the first time.
    for ($try = 0; $try -lt 5; $try++) {
        [Shown]::Close($Browser.Process.Id)
        if ($Browser.Process.WaitForExit(4000)) { break }
    }
    if (-not $Browser.Process.HasExited) {
        "$($Browser.Name) had to be ended" | Out-Host
        $Browser.Process.Kill()
        $Browser.Process.WaitForExit()
    }
    # The processes of its web engine take a moment longer.
    Start-Sleep -Milliseconds 1500
}

$server = & "$PSScriptRoot/serve.ps1" -Log "$Output/server.txt"
try {
    # The first opening makes the profile and sets up the ad blocker. It does not count.
    foreach ($browser in $all) { $null = Open-Browser $browser }
    Start-Sleep 20
    foreach ($browser in $all) { Close-Browser $browser }

    for ($round = 0; $round -lt $Openings; $round++) {
        # Whoever comes first can differ from the others, so everyone gets to.
        for ($turn = 0; $turn -lt $all.Count; $turn++) {
            $browser = $all[($round + $turn) % $all.Count]
            $window, $page = Open-Browser $browser
            $browser.Window += $window
            $browser.Page += $page
            Start-Sleep 1
            Close-Browser $browser
            if (-not $browser.Own) { continue }
            foreach ($match in (Select-String 'opening: (.+) after ([\d.]+) ms' $browser.Log).Matches) {
                $browser.Steps[$match.Groups[1].Value] += @([double]::Parse($match.Groups[2].Value, [cultureinfo]::InvariantCulture))
            }
        }
    }
}
finally {
    $server.Kill()
    foreach ($browser in $all) { if ($browser.Process -and -not $browser.Process.HasExited) { $browser.Process.Kill() } }
    Remove-Item Env:RUSTYSEARCH_DATA, Env:RUSTYSEARCH_INSTANCE, Env:RUST_LOG -ErrorAction SilentlyContinue
}

$lines = @("| Middle of $Openings openings, ms | Window | Page on the screen | Average | Pages from fastest to slowest |", '| --- | ---: | ---: | ---: | --- |')
foreach ($browser in $all) {
    $pages = ($browser.Page | Sort-Object | ForEach-Object { [math]::Round($_) }) -join ' '
    $lines += "| $($browser.Name) | $(Get-Median $browser.Window) | $(Get-Median $browser.Page) | $([math]::Round(($browser.Page | Measure-Object -Average).Average)) | $pages |"
}
foreach ($browser in $all | Where-Object { $_.Steps.Count }) {
    $lines += '', "$($browser.Name), counted from the start of its program:", ''
    foreach ($step in $browser.Steps.Keys) { $lines += "- $(Get-Median $browser.Steps[$step]) $step" }
}
$lines | Set-Content "$Output\opening.md"
$lines
