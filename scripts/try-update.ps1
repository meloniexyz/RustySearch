# Lets an installed RustySearch update itself from a server on this machine. Closing it has to leave
# nothing running, and the update has to wait until it is opened again.
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force "$Output\site" | Out-Null
$Output = (Resolve-Path $Output).Path
$site = "$Output\site"
$env:RUSTYSEARCH_DATA = "$Output\data"
$env:RUSTYSEARCH_UPDATES = 'http://127.0.0.1:9335/latest.json'
$env:RUST_LOG = 'info'
$app = "$env:LOCALAPPDATA\Programs\RustySearch"
$program = "$app\rustysearch.exe"
$ready = "$env:RUSTYSEARCH_DATA\update\99.0.0.exe"
# The installer puts this file back, which shows that it ran.
$marker = "$app\ublock\manifest.json"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Save-Screen($Name) {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save("$Output\$Name.png")
}
function Wait-Until($What, $Seconds, [scriptblock]$Check) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $Seconds) {
        if (& $Check) { return "{0} after {1:N1} s" -f $What, $watch.Elapsed.TotalSeconds }
        Start-Sleep -Milliseconds 100
    }
    Save-Screen 'failed'
    Get-ChildItem "$env:RUSTYSEARCH_DATA\update" -ErrorAction SilentlyContinue | Out-Host
    Get-Content "$Output\log*.txt" | Out-Host
    throw "waited $Seconds seconds, but not: $What"
}
# Its title tells it from a helper window without one, which exists before the real window does.
function Get-Browser($Name = 'rustysearch') { Get-Process $Name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like '*RustySearch' } | Select-Object -First 1 }
function Close-Browser {
    $null = Wait-Until 'the window is there to be closed' 20 { Get-Browser }
    $null = (Get-Browser).CloseMainWindow()
}
# RustySearch and the web engine's processes that belong to it.
function Get-Running {
    Get-CimInstance Win32_Process | Where-Object {
        $_.Name -like 'rustysearch*' -or ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like "*$env:RUSTYSEARCH_DATA*")
    }
}
function Test-Installing {
    $mutex = $null
    $found = [Threading.Mutex]::TryOpenExisting('Local\RustySearch.Setup', [ref]$mutex)
    if ($mutex) { $mutex.Dispose() }
    $found
}
function Publish($Digest) {
    ConvertTo-Json -Depth 4 @{
        tag_name = 'v99.0.0'
        assets   = @(@{ name = 'RustySearchSetup.exe'; browser_download_url = 'http://127.0.0.1:9335/RustySearchSetup.exe'; digest = "sha256:$Digest" })
    } | Set-Content "$site\latest.json"
}
function Start-Browser($Log) {
    $browser = Start-Process $program -PassThru -RedirectStandardError "$Output\log-$Log.txt"
    $null = $browser.Handle
    $browser
}

$setup = Start-Process $Installer -PassThru -Wait -ArgumentList '/VERYSILENT', "/LOG=`"$Output\install.txt`""
if ($setup.ExitCode -ne 0) { throw "the installer ended with $($setup.ExitCode)" }
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true}'
Copy-Item $Installer "$site\RustySearchSetup.exe"
$server = Start-Process python -PassThru -WindowStyle Hidden -ArgumentList '-m', 'http.server', '9335', '--bind', '127.0.0.1', '--directory', "`"$site`""

try {
    # A damaged download is never installed.
    Publish ('0' * 64)
    $browser = Start-Browser 'damaged'
    Wait-Until 'A damaged download is refused' 60 { Select-String -Quiet 'the installer has digest' "$Output\log-damaged.txt" }
    if (Test-Path $ready) { throw 'the damaged download was kept' }
    Close-Browser
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    Start-Sleep 2
    if (Test-Installing) { throw 'the damaged download was started' }

    # Closing RustySearch ends everything, and installs nothing.
    Publish (Get-FileHash $Installer -Algorithm SHA256).Hash.ToLower()
    $browser = Start-Browser 'close'
    Wait-Until 'The update is downloaded' 90 { Test-Path $ready }
    Start-Sleep 1
    Save-Screen 'update-1-ready'
    Remove-Item $marker
    Close-Browser
    Wait-Until 'Everything ends when RustySearch closes' 20 { -not (Get-Running) }
    for ($second = 0; $second -lt 20; $second++) {
        if (Test-Installing) { throw 'closing RustySearch installed the update' }
        if (Get-Running) { throw 'RustySearch started something after it was closed' }
        Start-Sleep 1
    }
    if ((Test-Path $marker) -or -not (Test-Path $ready)) { throw 'the update did not wait' }

    # With updates turned off, a waiting one is left alone.
    [IO.File]::WriteAllText("$env:RUSTYSEARCH_DATA\settings.json", '{"welcomed":true,"auto_update":false}')
    $browser = Start-Browser 'off'
    Wait-Until 'RustySearch opens without updating' 20 { Get-Browser }
    if ((Test-Installing) -or -not (Test-Path $ready)) { throw 'the update was installed although updates are off' }
    Close-Browser
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    [IO.File]::WriteAllText("$env:RUSTYSEARCH_DATA\settings.json", '{"welcomed":true}')

    # Opening RustySearch installs the update first. Opening it again meanwhile changes nothing.
    $browser = Start-Browser 'next'
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch opened without installing the update' }
    Wait-Until 'The update starts when RustySearch is opened' 20 { Test-Installing }
    $browser = Start-Browser 'early'
    if (-not $browser.WaitForExit(5000)) { throw 'RustySearch got in the way of the update' }
    Start-Sleep 2
    Save-Screen 'update-2-installing'
    Wait-Until 'RustySearch opens after the update' 120 { Get-Browser }
    if (-not (Test-Path $marker)) { throw 'the update did not replace the files' }
    Wait-Until 'The installer ends' 30 { -not (Test-Installing) }

    # The button in RustySearch asks for its tabs back, which also has to reach the other engine.
    foreach ($name in 'rustysearch', 'rustysearch-servo') {
        Get-Process rustysearch* | Stop-Process -Force -PassThru | Wait-Process
        $engine = if ($name -eq 'rustysearch') { 'webview2' } else { 'servo' }
        [IO.File]::WriteAllText("$env:RUSTYSEARCH_DATA\settings.json", "{`"default_engine`":`"$engine`",`"welcomed`":true}")
        # Not -Wait, which would also wait for the RustySearch that it opens.
        $setup = Start-Process $Installer -PassThru -ArgumentList '/SILENT', '/SUPPRESSMSGBOXES', '/OPEN=1', '/TABS=1'
        $null = $setup.Handle
        if (-not $setup.WaitForExit(120000)) { throw 'the installer did not end' }
        if ($setup.ExitCode -ne 0) { throw "the installer ended with $($setup.ExitCode)" }
        Wait-Until "$name opens with its tabs" 60 {
            (Get-Browser $name) -and (Get-CimInstance Win32_Process -Filter "Name='$name.exe'").CommandLine -like '*--installed --tabs*'
        }
    }
    Save-Screen 'update-3-servo'
}
finally {
    Stop-Process $server -ErrorAction SilentlyContinue
    Remove-Item "$site\RustySearchSetup.exe" -ErrorAction SilentlyContinue
    if (Test-Path "$app\unins000.exe") { Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT' -Wait }
}
