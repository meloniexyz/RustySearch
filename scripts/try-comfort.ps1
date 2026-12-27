# Checks what makes browsing comfortable: site icons, links that open in the background, links from
# other programs, the menu of a tab, finding text, suggestions in the address bar, pinned tabs, and
# reading mode.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUST_LOG = 'info,rustysearch=debug'
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true}'
$start = 'http://127.0.0.1:9334/comfort.html'

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Pointer {
    public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool paint);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(int flags, int x, int y, int data, IntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, int flags, IntPtr extra);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
}
'@
$null = [Pointer]::SetProcessDPIAware()

# RustySearch saves its tabs a few seconds after they change.
function Get-TabCount {
    try { (Get-Content "$env:RUSTYSEARCH_DATA\session.json" -Raw | ConvertFrom-Json).tabs.Count } catch { 0 }
}
function Save-Screen($Name) {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save("$Output\$Name.png")
}
function Wait-Until($What, [scriptblock]$Check) {
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        if ($browser.HasExited) { throw "RustySearch ended with $($browser.ExitCode) before: $What" }
        if (& $Check) { return "$What" }
        Start-Sleep -Milliseconds 200
    }
    Save-Screen 'failed'
    throw "timed out: $What"
}
function Get-Title { $browser.Refresh(); $browser.MainWindowTitle }
# Buttons: left is 2 and 4, right is 8 and 16, middle is 32 and 64.
function Click($X, $Y, $Down = 2) {
    $null = [Pointer]::SetCursorPos($corner.X + $X, $corner.Y + $Y)
    Start-Sleep -Milliseconds 300
    [Pointer]::mouse_event($Down, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Pointer]::mouse_event($Down * 2, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 500
}
function Send($Keys) {
    [Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Milliseconds 700
}

$server = & "$PSScriptRoot/serve.ps1" -Log "$Output/server.txt"
$browser = Start-Process $Program -PassThru -ArgumentList $start -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
try {
    Wait-Until 'the page opens' { (Get-Title) -eq 'Start - RustySearch' }
    $window = $browser.MainWindowHandle
    $null = [Pointer]::MoveWindow($window, 40, 40, 940, 660, $true)
    $null = [Pointer]::SetForegroundWindow($window)
    Start-Sleep 1
    $corner = New-Object Pointer+Point
    $null = [Pointer]::ClientToScreen($window, [ref]$corner)
    Wait-Until 'the site icon is saved' { Test-Path "$env:RUSTYSEARCH_DATA\icons\site-127.0.0.1_9334.png" }

    Click 200 180 32
    Wait-Until 'a middle click opens a tab' { (Get-TabCount) -eq 2 }
    Start-Sleep 1
    if ((Get-Title) -ne 'Start - RustySearch') { throw "a middle click brought $(Get-Title) to the front" }

    [Pointer]::keybd_event(0x11, 0, 0, [IntPtr]::Zero)
    Click 200 180
    [Pointer]::keybd_event(0x11, 0, 2, [IntPtr]::Zero)
    Wait-Until 'Ctrl and a click open a tab' { (Get-TabCount) -eq 3 }
    Start-Sleep 1
    if ((Get-Title) -ne 'Start - RustySearch') { throw "Ctrl and a click brought $(Get-Title) to the front" }

    Click 200 180
    Wait-Until 'a plain click brings the new tab to the front' { (Get-Title) -eq 'linked - RustySearch' }

    # A link from another program goes to the running copy.
    $second = Start-Process $Program -PassThru -ArgumentList "${start}?other-program"
    $null = $second.Handle
    if (-not $second.WaitForExit(10000)) { throw 'the second copy did not hand over its link' }
    Wait-Until 'the running copy opens it' { (Get-Title) -eq 'other-program - RustySearch' }
    Save-Screen 'tabs'

    # The menu of the first tab. It must not keep the processor busy while it waits.
    Click 100 20 8
    Wait-Until 'the menu opens' { [Pointer]::FindWindow('#32768', $null) -ne [IntPtr]::Zero }
    Save-Screen 'menu'
    $browser.Refresh(); $before = $browser.TotalProcessorTime
    Start-Sleep 3
    $browser.Refresh(); $used = ($browser.TotalProcessorTime - $before).TotalMilliseconds
    "The open menu used $used ms of processor time in 3 seconds"
    if ($used -gt 600) { throw 'the open menu keeps the processor busy' }
    # Up from the end: Reopen closed tab cannot be used yet but still counts, then the one we want.
    Send '{UP}{UP}{UP}{ENTER}'
    Wait-Until 'the other tabs close' { (Get-TabCount) -eq 1 -and (Get-Title) -eq 'Start - RustySearch' }

    # Mute it, and find text while the address bar has the focus.
    Click 100 20 8
    Wait-Until 'the menu opens again without moving the mouse' { [Pointer]::FindWindow('#32768', $null) -ne [IntPtr]::Zero }
    Send '{DOWN}{DOWN}{DOWN}{DOWN}{ENTER}'
    Save-Screen 'muted'
    Send '^l'
    Send '^f'
    Send 'words'
    Start-Sleep 1
    Save-Screen 'find'
    Send '{ESC}'
    Save-Screen 'found'

    Send '^l'
    Send 'linked'
    Save-Screen 'suggestions'
    Send '{DOWN}{ENTER}'
    Wait-Until 'a suggestion opens' { (Get-Title) -eq 'linked - RustySearch' }

    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
    if ($browser.ExitCode -ne 0) { throw "RustySearch ended with $($browser.ExitCode)" }

    # A tab that is still asleep has an icon too, although nothing was saved for its site.
    $icon = [IO.File]::Create("$PSScriptRoot\favicon.ico")
    [Drawing.SystemIcons]::Information.Save($icon)
    $icon.Close()
    Set-Content "$env:RUSTYSEARCH_DATA\session.json" "{`"tabs`":[{`"title`":`"Start`",`"url`":`"$start`"},{`"title`":`"asleep`",`"url`":`"http://localhost:9334/comfort.html?asleep`"}],`"active`":0}"
    $browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log2.txt"
    $null = $browser.Handle
    Wait-Until 'the tabs come back' { (Get-Title) -eq 'Start - RustySearch' }
    Wait-Until 'the sleeping tab has an icon' { Test-Path "$env:RUSTYSEARCH_DATA\icons\site-localhost_9334.png" }
    $window = $browser.MainWindowHandle
    $null = [Pointer]::MoveWindow($window, 40, 40, 940, 660, $true)
    $null = [Pointer]::SetForegroundWindow($window)
    Start-Sleep 1
    $corner = New-Object Pointer+Point
    $null = [Pointer]::ClientToScreen($window, [ref]$corner)
    Click 330 20 8
    Wait-Until 'the menu of the sleeping tab opens' { [Pointer]::FindWindow('#32768', $null) -ne [IntPtr]::Zero }
    # Reload cannot be used on it, but still counts.
    Send '{DOWN}{DOWN}{DOWN}{ENTER}'
    Wait-Until 'the tab is pinned in front' {
        $tabs = (Get-Content "$env:RUSTYSEARCH_DATA\session.json" -Raw | ConvertFrom-Json).tabs
        $tabs.Count -eq 2 -and $tabs[0].title -eq 'asleep' -and $tabs[0].pinned
    }
    Save-Screen 'pinned'
    Click 28 20
    Wait-Until 'a click opens the pinned tab' { (Get-Title) -eq 'asleep - RustySearch' }

    # The page gets the keyboard back after leaving the address bar, closing a tab, and using a button.
    Send '^l'
    Send 'zz{ESC}'
    Send 'k'
    Wait-Until 'the page gets keys after leaving the address bar' { (Get-Title) -eq 'key 1 - RustySearch' }
    Send '^t'
    Send '^w'
    Wait-Until 'closing a new tab shows the tab before it' { (Get-Title) -eq 'Start - RustySearch' }
    Send 'k'
    Wait-Until 'the page gets keys after closing a tab' { (Get-Title) -eq 'key 1 - RustySearch' }
    Send '^1'
    Click 134 62
    Wait-Until 'the button reloads the page' { (Get-Title) -eq 'asleep - RustySearch' }
    Send 'k'
    Wait-Until 'the page gets keys after using a button' { (Get-Title) -eq 'key 1 - RustySearch' }

    # Zoom belongs to a site: it stays when the page loads again, and other sites keep their size.
    function Get-Size { Start-Sleep 1; Send 'q'; (Get-Title) -replace ' - RustySearch', '' }
    function Assert-Size($What, $Expected) {
        $size = Get-Size
        if ($size -ne $Expected) { Save-Screen 'failed'; throw "$What has $size, not $Expected" }
        "$What has $size"
    }
    Assert-Size 'the page' 'size 100'
    $null = [Pointer]::SetCursorPos($corner.X + 200, $corner.Y + 400)
    [Pointer]::keybd_event(0x11, 0, 0, [IntPtr]::Zero)
    foreach ($notch in 1, 2) {
        [Pointer]::mouse_event(0x800, 0, 0, 120, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 300
    }
    [Pointer]::keybd_event(0x11, 0, 2, [IntPtr]::Zero)
    $zoomed = Get-Size
    if ($zoomed -eq 'size 100') { throw 'the wheel does not zoom' }
    "the wheel zooms to $zoomed"
    Save-Screen 'zoomed'
    Click 134 62
    Wait-Until 'the zoomed page loads again' { (Get-Title) -eq 'asleep - RustySearch' }
    Assert-Size 'the page after loading again' $zoomed
    Send '^2'
    Assert-Size 'the other site' 'size 100'
    Send '^l'
    Send 'localhost:9334/comfort.html?same-site{ENTER}'
    Wait-Until 'the other tab goes to the zoomed site' { (Get-Title) -eq 'same-site - RustySearch' }
    Assert-Size 'the zoomed site in another tab' $zoomed
    Send '%{LEFT}'
    Assert-Size 'the other site after going back' 'size 100'
    Send '^1'
    Start-Sleep 4
    $kept = (Get-Content "$env:RUSTYSEARCH_DATA\zoom.json" -Raw | ConvertFrom-Json).localhost
    if ("size $kept" -ne $zoomed) { throw "kept $kept, not $zoomed" }
    Send '^0'
    Assert-Size 'the page after Ctrl+0' 'size 100'

    # Reading mode, which Escape and going back leave again.
    Send '^l'
    Send 'localhost:9334/article.html{ENTER}'
    Wait-Until 'the article opens' { (Get-Title) -eq 'Article - RustySearch' }
    Start-Sleep 1
    Send '{F9}'
    Wait-Until 'F9 shows the article alone' { (Get-Title) -eq 'reading - RustySearch' }
    Save-Screen 'reading'
    Send '{ESC}'
    Wait-Until 'Escape shows the whole page' { (Get-Title) -eq 'page - RustySearch' }
    Send '{F9}'
    Wait-Until 'F9 shows the article again' { (Get-Title) -eq 'reading - RustySearch' }
    Send '%{LEFT}'
    Wait-Until 'going back shows the whole page' { (Get-Title) -eq 'page - RustySearch' }
    Send '%{LEFT}'
    Wait-Until 'going back again leaves the page' { (Get-Title) -match '^(asleep|size 100) - ' }
    Send '{F9}'
    Start-Sleep 1
    Save-Screen 'no-article'
    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close the second time' }
    $failures = Select-String -Path "$Output\log.txt", "$Output\log2.txt" -Pattern 'could not', 'too old'
    if ($failures) { throw "the log has errors: $failures" }
}
finally {
    if (-not $browser.HasExited) { $browser.Kill() }
    $server.Kill()
    Get-Content "$Output\log.txt", "$Output\log2.txt" -ErrorAction SilentlyContinue
    Remove-Item "$PSScriptRoot\favicon.ico" -ErrorAction SilentlyContinue
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
