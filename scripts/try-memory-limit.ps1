# Checks the memory limit: above it, background tabs sleep early, the one that was left first before the
# others, the page in front goes on, and a sleeping tab loads again when it is shown.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUST_LOG = 'info,rustysearch=debug'
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
# RustySearch always takes more than 1 MB.
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"memory_limit":1}'
$log = "$Output\server.txt"

function Get-Lines($What) { @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -like "*/$What *" }).Count }
function Get-Sleeps { @(Select-String -Path "$Output\log.txt" -Pattern 'tab (\d+) sleeps early' | ForEach-Object { [int]$_.Matches[0].Groups[1].Value }) }
function Wait-Until($What, $Seconds, [scriptblock]$Check) {
    for ($attempt = 0; $attempt -lt $Seconds * 4; $attempt++) {
        if ($browser.HasExited) { throw "RustySearch ended with $($browser.ExitCode) before: $What" }
        if (& $Check) { return "$What" }
        Start-Sleep -Milliseconds 250
    }
    throw "timed out: $What"
}
function Open-Tab($Tab) {
    Start-Process $Program -ArgumentList "http://127.0.0.1:9335/page?$Tab" -Wait
    Wait-Until "the page '$Tab' runs" 20 { (Get-Lines "tick?$Tab") -gt 2 }
}

$server = Start-Process python -PassThru -ArgumentList '-u', "`"$PSScriptRoot\low-end-server.py`"" -RedirectStandardOutput $log -RedirectStandardError "$Output\server-errors.txt"
Start-Sleep 2
$browser = Start-Process $Program -PassThru -ArgumentList 'http://127.0.0.1:9335/page?first' -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
try {
    Wait-Until 'the first page runs' 60 { (Get-Lines 'tick?first') -gt 2 }
    Open-Tab 'second'
    $left = Get-Date
    Open-Tab 'front'
    Start-Sleep 30
    if ((Get-Sleeps).Count) { throw 'a tab went to sleep right after it was left' }
    Wait-Until 'both background tabs sleep' 90 { (Get-Sleeps).Count -eq 2 }
    if (((Get-Date) - $left).TotalSeconds -lt 58) { throw 'the second tab went to sleep too soon' }
    $sleeps = Get-Sleeps
    if ($sleeps[0] -ge $sleeps[1]) { throw "the tabs went to sleep in the wrong order: $sleeps" }

    # Longer than it takes until the limit is looked at again.
    Start-Sleep 35
    if ((Get-Sleeps).Count -ne 2) { throw 'the page in front went to sleep' }
    $before = Get-Lines 'tick?front'
    Wait-Until 'the page in front goes on' 10 { (Get-Lines 'tick?front') -gt $before }

    # Ctrl+1 loads the first one again.
    Add-Type -AssemblyName System.Windows.Forms
    $null = (New-Object -ComObject WScript.Shell).AppActivate($browser.Id)
    [Windows.Forms.SendKeys]::SendWait('^1')
    Wait-Until 'a sleeping tab loads again' 20 { (Get-Lines 'page?first') -eq 2 }

    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    if ($browser.ExitCode -ne 0) { throw "RustySearch ended with $($browser.ExitCode)" }
    if (Select-String -Path "$Output\log.txt" -Pattern 'could not') { throw 'the log has errors' }
}
finally {
    if (-not $browser.HasExited) { $browser.Kill() }
    $server.Kill()
    Get-Content "$Output\log.txt" -ErrorAction SilentlyContinue
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
