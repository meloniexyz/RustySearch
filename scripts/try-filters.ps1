# Lets RustySearch move to newer ad filters from a server on this machine, while a page is open. Ads have to
# stay blocked all the way. The old filters block one made-up address and the new ones another, which
# tells them apart.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output,
    # Also looks into a page on YouTube. Newer versions of WebView2 do not allow that on GitHub's machines.
    [switch]$YouTube
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force "$Output\site", "$Output\data" | Out-Null
$Output = (Resolve-Path $Output).Path
$site = "$Output\site"
$app = "$Output\app"
$downloads = "$Output\data\filters"
$env:RUSTYSEARCH_DATA = "$Output\data"
$env:RUSTYSEARCH_FILTERS = 'http://127.0.0.1:9336/latest.json'
$env:RUST_LOG = 'info'
if ($YouTube) { $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333' }
[IO.File]::WriteAllText("$env:RUSTYSEARCH_DATA\settings.json", '{"welcomed":true}')

function Wait-Until($What, $Seconds, [scriptblock]$Check) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $Seconds) {
        if (& $Check) { "{0} after {1:N1} s" -f $What, $watch.Elapsed.TotalSeconds | Out-Host; return }
        Start-Sleep -Milliseconds 200
    }
    throw "waited $Seconds seconds, but not: $What"
}
function Test-Log($Text) { [bool](Select-String -SimpleMatch $Text $script:log -Quiet) }
# How often the page got through to an address so far.
function Measure-Reached($Name) { @(Select-String -SimpleMatch "GET /$Name" "$Output\server.txt").Count }
# What gets through within two seconds from now.
function Assert-Blocked($Blocked, $Open) {
    $names = $Blocked, $Open, 'host-shut'
    $before = $names | ForEach-Object { Measure-Reached $_ }
    Start-Sleep 2
    $after = $names | ForEach-Object { Measure-Reached $_ }
    $new = 0..2 | ForEach-Object { $after[$_] - $before[$_] }
    "Got through: $Blocked $($new[0]), $Open $($new[1]), blocked requests to an ad host $($new[2])" | Out-Host
    if ($new[0] -or -not $new[1] -or -not $new[2]) { throw 'these are not the right filters' }
}
function Start-Browser($Log) {
    $script:log = "$Output\log-$Log.txt"
    $browser = Start-Process "$app\rustysearch.exe" -PassThru -ArgumentList 'http://127.0.0.1:9336/filters.html' -RedirectStandardError $script:log
    $null = $browser.Handle
    $browser
}
function Close-Browser($Browser) {
    $null = $Browser.CloseMainWindow()
    if (-not $Browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    # WebView2 keeps its data folder for a moment after the window is gone.
    Start-Sleep 3
}
# Makes a copy of the filters say that it is another version, and block `/$Mark`.
function Set-Filters($Folder, $Version, $Mark) {
    $manifest = "$Folder\manifest.json"
    $text = [IO.File]::ReadAllText($manifest) -replace '"version": "[\d.]+"', "`"version`": `"$Version`""
    [IO.File]::WriteAllText($manifest, $text)
    $rules = "$Folder\rulesets\main\ublock-filters.json"
    $rule = "{`"id`":900001,`"action`":{`"type`":`"block`"},`"condition`":{`"urlFilter`":`"/$Mark`"}}"
    [IO.File]::WriteAllText($rules, ([IO.File]::ReadAllText($rules) -replace '^\s*\[', "[$rule,"))
}
function Publish($Version, $Digest) {
    $name = "filters-$Version.zip"
    if (-not $Digest) { $Digest = (Get-FileHash "$site\$name" -Algorithm SHA256).Hash.ToLower() }
    ConvertTo-Json -Depth 4 @{
        tag_name = 'filters'
        assets   = @(@{ name = $name; browser_download_url = "http://127.0.0.1:9336/$name"; digest = "sha256:$Digest" })
    } | Set-Content "$site\latest.json"
}

$folder = Split-Path (Resolve-Path $Program).Path
New-Item -ItemType Directory $app | Out-Null
Copy-Item $Program $app
Copy-Item "$folder\ublock" "$app\ublock" -Recurse
Copy-Item "$folder\ublock" "$Output\new" -Recurse
Copy-Item "$PSScriptRoot\filters.html" $site
Set-Filters "$app\ublock" '2026.1.1' 'old-mark'
Set-Filters "$Output\new" '2099.101.1' 'new-mark'
[IO.Compression.ZipFile]::CreateFromDirectory("$Output\new", "$site\filters-2099.101.1.zip")
# The web engine refuses this one.
New-Item -ItemType Directory "$Output\bad" | Out-Null
[IO.File]::WriteAllText("$Output\bad\manifest.json", '{"name":"bad","version":"2099.102.1"}')
[IO.Compression.ZipFile]::CreateFromDirectory("$Output\bad", "$site\filters-2099.102.1.zip")

$server = Start-Process python -PassThru -ArgumentList '-u', '-m', 'http.server', '9336', '--bind', '127.0.0.1', '--directory', "`"$site`"" -RedirectStandardError "$Output\server.txt"
$browser = $null
try {
    # A download that is not what the release says is thrown away.
    Publish '2099.101.1' ('0' * 64)
    $browser = Start-Browser '1-damaged'
    Wait-Until 'The damaged download is refused' 90 { Test-Log 'the ad filters have digest' }
    Assert-Blocked 'old-mark' 'new-mark'
    if (Get-ChildItem $downloads -Directory) { throw 'the damaged download was kept' }
    Close-Browser $browser

    # The old filters go on for a minute, and then the new ones take over in the same page.
    Publish '2099.101.1'
    $browser = Start-Browser '2-update'
    Wait-Until 'The filters are downloaded' 90 { Test-Log 'downloaded ad filters 2099.101.1' }
    Wait-Until 'The new filters take over' 90 { Test-Log 'the ad filters are now version 2099.101.1' }
    if (Test-Log 'the ad blocker was ready') { throw 'the pages had to wait for the ad blocker' }
    Start-Sleep 1
    Assert-Blocked 'new-mark' 'old-mark'
    if ($YouTube) {
        # A second start hands its address to the running copy.
        Start-Process "$app\rustysearch.exe" -ArgumentList 'https://www.youtube.com/' -Wait
        node "$PSScriptRoot\check-blocker.mjs" 9333 on
        if ($LASTEXITCODE -ne 0) { throw 'the new filters do not work on YouTube' }
    }
    Close-Browser $browser

    # They are still there after a restart, without setting them up again. One that does not work changes nothing.
    Publish '2099.102.1'
    $browser = Start-Browser '3-again'
    Wait-Until 'The page opens again' 30 { Test-Log 'the ad filters are version 2099.101.1' }
    Start-Sleep 2
    Assert-Blocked 'new-mark' 'old-mark'
    Wait-Until 'Filters that do not work are given up' 90 { Test-Log 'could not load ad filters 2099.102.1' }
    Assert-Blocked 'new-mark' 'old-mark'
    if (Test-Log 'the ad blocker was ready') { throw 'the pages had to wait for the ad blocker again' }
    Close-Browser $browser

    # The button in Settings refuses the version in use. The page goes back to the one before, here the first.
    [IO.File]::WriteAllText("$downloads\refused.json", '["2099.102.1","2099.101.1"]')
    $browser = Start-Browser '4-back'
    Wait-Until 'The filters before take over' 120 { Test-Log 'the ad filters are now version 2026.1.1' }
    if (Test-Log 'the ad blocker was ready') { throw 'the pages had to wait to go back' }
    Start-Sleep 1
    Assert-Blocked 'old-mark' 'new-mark'
    Close-Browser $browser

    # Older versions of RustySearch did not write down what is in use. Then it sets up the ones that came
    # with the program again.
    Remove-Item $downloads -Recurse
    $browser = Start-Browser '5-unknown'
    Wait-Until 'The filters that came with the program are back' 60 { Test-Log 'the ad filters are now version 2026.1.1' }
    Start-Sleep 2
    Assert-Blocked 'old-mark' 'new-mark'
    Close-Browser $browser

    $through = Measure-Reached 'host-open'
    if ($through) { throw "$through ads got through on the way" }
    'No ad got through at any time.'
}
finally {
    if ($browser -and -not $browser.HasExited) { $browser.Kill() }
    Stop-Process $server -ErrorAction SilentlyContinue
    Get-ChildItem "$Output\log-*.txt" | ForEach-Object { "--- $($_.Name)"; Get-Content $_ }
    Remove-Item $app, "$Output\new", "$Output\bad", $site, $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
