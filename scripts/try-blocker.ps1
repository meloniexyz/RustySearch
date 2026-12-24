# Opens YouTube in RustySearch, first with ad blocking on and then with it switched off.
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
    foreach ($state in 'on', 'off') {
        $block = if ($state -eq 'on') { 'true' } else { 'false' }
        Set-Content "$env:RUSTYSEARCH_DATA\settings.json" "{`"welcomed`":true,`"block_ads`":$block}"
        $browser = Start-Process $Program -PassThru -ArgumentList 'https://www.youtube.com/' -RedirectStandardError "$Output\log-$state.txt"
        node "$PSScriptRoot\check-blocker.mjs" 9333 $state
        $result = $LASTEXITCODE
        $null = $browser.CloseMainWindow()
        if (-not $browser.WaitForExit(10000)) { $browser.Kill(); throw 'RustySearch did not close' }
        Get-Content "$Output\log-$state.txt"
        if ($result -ne 0) { exit $result }
        # WebView2 keeps its data folder for a moment after the window is gone.
        Start-Sleep 3
    }
}
finally {
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
