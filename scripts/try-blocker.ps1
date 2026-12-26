# Opens YouTube in RustySearch: right after installing on a busy PC, after a restart, and with ad blocking off.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUST_LOG = 'info'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333'
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null

try {
    foreach ($start in 'new', 'again', 'off') {
        $state = if ($start -eq 'off') { 'off' } else { 'on' }
        $block = if ($state -eq 'on') { 'true' } else { 'false' }
        Set-Content "$env:RUSTYSEARCH_DATA\settings.json" "{`"welcomed`":true,`"block_ads`":$block}"
        # The first start is on a busy PC. The ad blocker sets itself up then, and has to get its turn.
        $busy = @(if ($start -eq 'new') {
            1..$env:NUMBER_OF_PROCESSORS | ForEach-Object {
                Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', 'while ($true) {}'
            }
        })
        $browser = Start-Process $Program -PassThru -ArgumentList 'https://www.youtube.com/' -RedirectStandardError "$Output\log-$start.txt"
        node "$PSScriptRoot\check-blocker.mjs" 9333 $state
        $result = $LASTEXITCODE
        $busy | Stop-Process
        $null = $browser.CloseMainWindow()
        if (-not $browser.WaitForExit(10000)) { $browser.Kill(); throw 'RustySearch did not close' }
        Get-Content "$Output\log-$start.txt"
        if ($result -ne 0) { exit $result }
        if ($start -eq 'new' -and -not (Select-String 'the ad blocker was ready' "$Output\log-new.txt" -Quiet)) {
            throw 'The page that tests the ad blocker never found it ready'
        }
        # WebView2 keeps its data folder for a moment after the window is gone.
        Start-Sleep 3
    }
}
finally {
    $busy | Stop-Process -ErrorAction SilentlyContinue
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
