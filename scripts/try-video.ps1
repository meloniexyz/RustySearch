# Starts RustySearch on a page with a video and checks that the video really plays.
# Without -Video it plays streamed-video.html, which streams the way YouTube does. YouTube itself
# asks GitHub's machines to sign in, so try it from a normal PC:
#   scripts\try-video.ps1 -Program rustysearch.exe -Output try -Video https://www.youtube.com/watch?v=aqz-KE-bpKQ
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output,
    [string]$Video = 'http://127.0.0.1:9334/streamed-video.html'
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUST_LOG = 'info'
# WebView2 reads this itself. The port lets the check below look inside the page.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333 --autoplay-policy=no-user-gesture-required'

$server = Start-Process python -PassThru -ArgumentList '-m', 'http.server', '9334', '--bind', '127.0.0.1', '--directory', "`"$PSScriptRoot`"" -RedirectStandardError "$Output\server.txt"
$null = Invoke-WebRequest 'http://127.0.0.1:9334/' -MaximumRetryCount 10 -RetryIntervalSec 1
$browser = Start-Process $Program -PassThru -ArgumentList '--engine', 'webview2', $Video -RedirectStandardError "$Output\log.txt"
try {
    node "$PSScriptRoot\check-video.mjs" 9333
    $result = $LASTEXITCODE

    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save("$Output\screen.png")

    $browser.Refresh()
    "RustySearch itself: {0:N0} MB private" -f ($browser.PrivateMemorySize64 / 1MB)
    $pages = Get-Process msedgewebview2 -ErrorAction SilentlyContinue
    "WebView2: {0:N0} MB private in {1} processes" -f (($pages | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB), $pages.Count
    Get-Content "$Output\log.txt"
}
finally {
    $server.Kill()
    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { $browser.Kill(); throw 'RustySearch did not close' }
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
exit $result
