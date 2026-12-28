# Visits real sites and YouTube videos in RustySearch, with ad blocking on and off, to see that ads really go away.
# YouTube asks GitHub's machines to sign in, so its videos only play on a normal PC. The sound is off.
#   scripts\try-ads.ps1 -Program rustysearch.exe -Output try
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUSTYSEARCH_INSTANCE = 'try-ads'
$env:RUST_LOG = 'info'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333 --mute-audio --autoplay-policy=no-user-gesture-required --disable-features=CalculateNativeWinOcclusion'
try {
    foreach ($state in 'on', 'off') {
        New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
        $block = if ($state -eq 'on') { 'true' } else { 'false' }
        Set-Content "$env:RUSTYSEARCH_DATA\settings.json" "{`"welcomed`":true,`"auto_update`":false,`"block_ads`":$block}"
        $browser = Start-Process $Program -PassThru -ArgumentList '--engine', 'webview2', 'https://example.com/' -RedirectStandardError "$Output\log-$state.txt"
        $null = $browser.Handle
        # The ad blocker sets itself up on the first start.
        Start-Sleep 20
        "Ad blocking $state"
        node "$PSScriptRoot\check-ads.mjs" 9333 "$Output\ads-$state.json"
        $result = $LASTEXITCODE
        if ($result -ne 0) { Get-Content "$Output\log-$state.txt" }
        $null = $browser.CloseMainWindow()
        if (-not $browser.WaitForExit(10000)) { $browser.Kill() }
        if ($result -ne 0) { exit $result }
        Start-Sleep 3
        Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
    }
}
finally {
    Remove-Item Env:RUSTYSEARCH_DATA, Env:RUSTYSEARCH_INSTANCE, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue
}
