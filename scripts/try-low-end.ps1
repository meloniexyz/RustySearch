# Checks low-end mode: pages in the background stand still and go on when they are shown, pages are
# asked to leave out animations, and a tab that downloads something stays awake until it is done.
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
# Tabs would sleep after a minute, which is before the download is done.
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"low_end":true,"sleep_after":1}'
$log = "$Output\server.txt"
$file = Join-Path (New-Object -ComObject Shell.Application).Namespace('shell:Downloads').Self.Path 'slow.bin'
if (Test-Path $file) { throw "$file is in the way" }

function Get-Lines($What) { @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -like "*/$What *" }).Count }
function Wait-Until($What, $Seconds, [scriptblock]$Check) {
    for ($attempt = 0; $attempt -lt $Seconds * 4; $attempt++) {
        if ($browser.HasExited) { throw "RustySearch ended with $($browser.ExitCode) before: $What" }
        if (& $Check) { return "$What" }
        Start-Sleep -Milliseconds 250
    }
    throw "timed out: $What"
}
function Test-Running($Tab) {
    $before = Get-Lines "tick?$Tab"
    Start-Sleep 4
    (Get-Lines "tick?$Tab") -gt $before
}
function Open-Tab($Tab) {
    Start-Process $Program -ArgumentList "http://127.0.0.1:9335/page?$Tab" -Wait
    Wait-Until "the page '$Tab' runs" 20 { (Get-Lines "tick?$Tab") -gt 2 }
}

$server = Start-Process python -PassThru -ArgumentList '-u', "`"$PSScriptRoot\low-end-server.py`"" -RedirectStandardOutput $log -RedirectStandardError "$Output\server-errors.txt"
Start-Sleep 2
$browser = Start-Process $Program -PassThru -ArgumentList 'http://127.0.0.1:9335/page?download' -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
try {
    Wait-Until 'the first page runs' 60 { (Get-Lines 'tick?download') -gt 2 }
    Wait-Until 'its download starts' 20 { (Get-Lines 'slow.bin') -eq 1 }
    Open-Tab 'quiet'
    Open-Tab 'front'
    if ((Get-Lines 'still*') -ne 3) { throw 'the pages were not asked to leave out animations' }

    Wait-Until 'the page in the background stands still' 40 { -not (Test-Running 'quiet') }
    if (-not (Test-Running 'download')) { throw 'the page that downloads something stands still too' }
    if (-not (Test-Running 'front')) { throw 'the page in front stands still' }

    # Ctrl+2 brings it back, as it was.
    Add-Type -AssemblyName System.Windows.Forms
    $null = (New-Object -ComObject WScript.Shell).AppActivate($browser.Id)
    [Windows.Forms.SendKeys]::SendWait('^2')
    Wait-Until 'it goes on when it is shown' 10 { Test-Running 'quiet' }
    if ((Get-Lines 'page?quiet') -ne 1) { throw 'the page had to load again' }

    Wait-Until 'the download finishes' 120 { (Test-Path $file) -and (Get-Item $file).Length -eq 90KB }
    Wait-Until 'its page stands still after that' 40 { -not (Test-Running 'download') }

    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    if ($browser.ExitCode -ne 0) { throw "RustySearch ended with $($browser.ExitCode)" }
    if (Select-String -Path "$Output\log.txt" -Pattern 'could not') { throw 'the log has errors' }
}
finally {
    if (-not $browser.HasExited) { $browser.Kill() }
    $server.Kill()
    Get-Content "$Output\log.txt" -ErrorAction SilentlyContinue
    Remove-Item $file -ErrorAction SilentlyContinue
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
