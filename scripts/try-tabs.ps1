# Opens and closes tabs quickly, and lets a page crash. RustySearch has to survive both.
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
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true}'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -Name Win -Namespace Try -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);'

function Get-Pages {
    try { @((Invoke-RestMethod 'http://127.0.0.1:9333/json') | Where-Object type -eq 'page') } catch { @() }
}
function Wait-Until($What, [scriptblock]$Check) {
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        if ($browser.HasExited) { throw "RustySearch ended with $($browser.ExitCode) before: $What" }
        if (& $Check) { return "$What" }
        Start-Sleep -Milliseconds 200
    }
    Get-Pages | ForEach-Object { "left: $($_.url) | $($_.title)" } | Out-Host
    Add-Type -AssemblyName System.Drawing
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $m = New-Object IO.MemoryStream; $image.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
    "SHOT tabs$env:ROUND " + [Convert]::ToBase64String($m.ToArray()) | Out-Host
    throw "timed out: $What"
}
function Send($Keys, $Wait) {
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds $Wait
}

$browser = Start-Process $Program -PassThru -ArgumentList 'https://example.com/' -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
try {
    Wait-Until 'the first page opens' { (Get-Pages).url -contains 'https://example.com/' }
    $browser.Refresh()
    $null = [Try.Win]::SetForegroundWindow($browser.MainWindowHandle)
    Start-Sleep 1

    Send '^t' 400
    Send 'https://example.org/{ENTER}' 0
    Wait-Until 'a second tab opens' { (Get-Pages).url -contains 'https://example.org/' }
    Send '^w' 0
    Wait-Until 'the second tab closes' { (Get-Pages).Count -eq 1 }

    # Close tabs at different moments while they load.
    foreach ($wait in 0, 50, 100, 200, 400, 800, 1600, 3000) {
        Send '^t' 300
        Send 'https://www.youtube.com/{ENTER}' $wait
        Send '^w' 300
    }
    Wait-Until 'the quickly closed tabs are gone' { (Get-Pages).Count -eq 1 }

    node "$PSScriptRoot\crash-page.mjs" 9333
    Start-Sleep 3
    Send '^t' 400
    Send 'https://example.org/{ENTER}' 0
    Wait-Until 'a tab opens after another one crashed' { (Get-Pages).url -contains 'https://example.org/' }

    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    if ($browser.ExitCode -ne 0) { throw "RustySearch ended with $($browser.ExitCode)" }
}
finally {
    if (-not $browser.HasExited) { $browser.Kill() }
    Get-Content "$Output\log.txt"
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
