# Temporary: plays the same videos with two builds in turns, each time from a fresh profile.
param([Parameter(Mandatory)][Collections.IDictionary]$Browsers, [Parameter(Mandatory)][string]$Output, [int]$Rounds = 6)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_INSTANCE = 'look-youtube'
$env:RUST_LOG = 'info'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333 --mute-audio --autoplay-policy=no-user-gesture-required'
$names = @($Browsers.Keys)
try {
    for ($round = 0; $round -lt $Rounds; $round++) {
        for ($turn = 0; $turn -lt $names.Count; $turn++) {
            $name = $names[($round + $turn) % $names.Count]
            $env:RUSTYSEARCH_DATA = "$Output\data-$round-$name"
            New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
            Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"auto_update":false,"block_ads":true}'
            $browser = Start-Process (Resolve-Path $Browsers[$name]).Path -PassThru -ArgumentList '--engine', 'webview2', 'https://example.com/' -RedirectStandardError "$Output\log-$round-$name.txt"
            $null = $browser.Handle
            Start-Sleep 15
            "== round $round, $name, $(Get-Date -Format T)"
            node "$PSScriptRoot\look-youtube.mjs" 9333 "$Output\$round-$name.json"
            Get-Content "$Output\log-$round-$name.txt"
            $null = $browser.CloseMainWindow()
            if (-not $browser.WaitForExit(10000)) { $browser.Kill() }
            Start-Sleep 3
            Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
finally {
    Remove-Item Env:RUSTYSEARCH_DATA, Env:RUSTYSEARCH_INSTANCE, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue
}
