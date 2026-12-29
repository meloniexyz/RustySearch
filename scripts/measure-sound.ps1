# Measures what a YouTube tab costs in view, while its tab is hidden, and when someone comes back. YouTube asks
# GitHub's machines to sign in, so run it on a normal PC. It plays very quietly. Takes about 7 minutes.
#   scripts\measure-sound.ps1 -Program rustysearch.exe -Output try
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force "$Output\data" | Out-Null
$Output = (Resolve-Path $Output).Path
$Program = (Resolve-Path $Program).Path
Set-Content "$Output\data\settings.json" '{"welcomed":true,"auto_update":false,"restore_tabs":false,"default_warning":false}'
$env:RUSTYSEARCH_DATA = "$Output\data"
$env:RUSTYSEARCH_INSTANCE = 'sound'
$env:RUST_LOG = 'info,rustysearch=debug'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333 --disable-features=CalculateNativeWinOcclusion'
$browser = Start-Process $Program -PassThru -ArgumentList '--engine', 'webview2', 'https://example.com/' -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
try {
    "RustySearch $((Get-Item $Program).VersionInfo.ProductVersion)"
    # The ad blocker sets itself up on the first start.
    Start-Sleep 25
    node "$PSScriptRoot\check-sound.mjs" 9333 $browser.Id $Program
    Select-String -Path "$Output\log.txt" -Pattern 'stands still', 'rests', 'could not' | ForEach-Object Line
}
finally {
    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { $browser.Kill() }
    Remove-Item Env:RUSTYSEARCH_DATA, Env:RUSTYSEARCH_INSTANCE, Env:RUST_LOG, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue
}
