# Starts the packaged Servo program and checks that it draws a page, shows an article in reading mode,
# and closes cleanly.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUST_LOG = 'info'

$server = & "$PSScriptRoot/serve.ps1" -Log "$Output/server.txt"
try {
    $browser = Start-Process $Program -PassThru -ArgumentList '--engine', 'servo', 'http://127.0.0.1:9334/drawn.html' -RedirectStandardError "$Output\log.txt"
    $null = $browser.Handle # Without this, PowerShell does not keep the exit code.

    $drawn = $false
    for ($second = 0; $second -lt 60 -and -not $drawn -and -not $browser.HasExited; $second++) {
        Start-Sleep 1
        $drawn = [bool](Select-String -Path "$Output\server.txt" -Pattern 'GET /drawn ' -Quiet)
    }
    if ($browser.HasExited) { throw 'the program ended by itself with code 0x{0:X8}' -f $browser.ExitCode }
    if (-not $drawn) { $browser.Kill(); throw 'the page was never drawn' }

    $browser.Refresh()
    "The page was drawn. Servo uses {0:N0} MB private" -f ($browser.PrivateMemorySize64 / 1MB)

    function Wait-Request($Path) {
        for ($attempt = 0; $attempt -lt 60; $attempt++) {
            if (Select-String -Path "$Output\server.txt" -Pattern "GET $Path " -Quiet) { return "The page asked for $Path" }
            Start-Sleep -Milliseconds 500
        }
        $browser.Kill()
        throw "the page never asked for $Path"
    }
    # A second copy hands its address over to the first one.
    $second = Start-Process $Program -PassThru -ArgumentList '--engine', 'servo', 'http://127.0.0.1:9334/article.html'
    if (-not $second.WaitForExit(20000)) { $second.Kill(); $browser.Kill(); throw 'the second copy did not hand over its address' }
    Wait-Request '/article.html'
    Start-Sleep 3
    $shell = New-Object -ComObject WScript.Shell
    $null = $shell.AppActivate($browser.Id)
    Start-Sleep 1
    $shell.SendKeys('{F9}')
    Wait-Request '/now-reading'
    $shell.SendKeys('{ESC}')
    Wait-Request '/now-page'

    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(20000)) { $browser.Kill(); throw 'the program did not close' }
    if ($browser.ExitCode -ne 0) { throw 'the program closed with code 0x{0:X8}' -f $browser.ExitCode }
}
finally {
    $server.Kill()
    foreach ($log in 'log.txt', 'server.txt') { Get-Content "$Output\$log" -ErrorAction SilentlyContinue }
}
