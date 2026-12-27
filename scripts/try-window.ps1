# Checks the window without a title bar: dragging it and its tabs, the window buttons, and closing.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true}'
Set-Content "$env:RUSTYSEARCH_DATA\session.json" '{"tabs":[{"title":"One","url":"https://example.com/"},{"title":"Two","url":"https://example.org/"}],"active":0}'

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    public struct Rect { public int Left, Top, Right, Bottom; }
    public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool paint);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out Rect r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out Rect r);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr w, int message, IntPtr a, IntPtr b);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string name, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, int message, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr w);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr w);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int how);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(int flags, int x, int y, int data, IntPtr extra);
    public static int Hit(IntPtr w, int x, int y) {
        return (int)SendMessage(w, 0x84, IntPtr.Zero, (IntPtr)((y << 16) | (x & 0xffff)));
    }
}
'@
$null = [Win]::SetProcessDPIAware()

function Assert($What, $Actual, $Expected) {
    if ($Actual -ne $Expected) { throw "$What is $Actual, not $Expected" }
    "$What is $Actual"
}
function Save-Screen($Name) {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save("$Output\$Name.png")
}
function Click($X, $Y) {
    $null = [Win]::SetCursorPos($X, $Y)
    Start-Sleep -Milliseconds 300
    [Win]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [Win]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep 1
}

$browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
try {
    for ($attempt = 0; $attempt -lt 60 -and $browser.MainWindowTitle -notlike '*RustySearch'; $attempt++) { Start-Sleep -Milliseconds 250; $browser.Refresh() }
    $window = $browser.MainWindowHandle
    $null = [Win]::MoveWindow($window, 60, 60, 900, 600, $true)
    $null = [Win]::SetForegroundWindow($window)
    Start-Sleep 1
    Save-Screen 'window'

    $outer = New-Object Win+Rect; $null = [Win]::GetWindowRect($window, [ref]$outer)
    $inner = New-Object Win+Rect; $null = [Win]::GetClientRect($window, [ref]$inner)
    $corner = New-Object Win+Point; $null = [Win]::ClientToScreen($window, [ref]$corner)
    $right = $corner.X + $inner.Right
    Assert 'Space above the tabs' ($corner.Y - $outer.Top) 0
    Assert 'The strip next to the tabs' ([Win]::Hit($window, $right - 200, $corner.Y + 20)) 2
    Assert 'A tab' ([Win]::Hit($window, $corner.X + 60, $corner.Y + 20)) 1
    Assert 'The top edge' ([Win]::Hit($window, $right - 200, $corner.Y + 1)) 12
    Assert 'The top edge of a tab' ([Win]::Hit($window, $corner.X + 60, $corner.Y + 1)) 12

    # At the top of the screen, a tab goes all the way up.
    $null = [Win]::MoveWindow($window, 60, 0, 900, 600, $true)
    Start-Sleep 1
    Assert 'A tab at the top of the screen' ([Win]::Hit($window, $corner.X + 60, 0)) 1
    Assert 'The strip at the top of the screen' ([Win]::Hit($window, $right - 200, 0)) 12
    $null = [Win]::MoveWindow($window, 60, 60, 900, 600, $true)
    Start-Sleep 1

    # Maximise with the button, and go back with a double-click on the strip.
    Click ($right - 69) ($corner.Y + 20)
    Assert 'Maximised' ([Win]::IsZoomed($window)) $true
    $corner = New-Object Win+Point; $null = [Win]::ClientToScreen($window, [ref]$corner)
    Assert 'Top of the maximised window' $corner.Y 0
    Assert 'A tab at the top of the maximised window' ([Win]::Hit($window, 60, 0)) 1
    Assert 'The strip at the top of the maximised window' ([Win]::Hit($window, 700, 0)) 2
    Save-Screen 'maximised'
    $null = [Win]::SendMessage($window, 0xA3, [IntPtr]2, [IntPtr]((20 -shl 16) -bor 700))
    Start-Sleep 1
    Assert 'Maximised' ([Win]::IsZoomed($window)) $false

    Click ($right - 115) ($outer.Top + 20)
    Assert 'Minimised' ([Win]::IsIconic($window)) $true
    $null = [Win]::ShowWindow($window, 9)
    $null = [Win]::SetForegroundWindow($window)
    Start-Sleep 1
    Save-Screen 'restored'

    # Drag the second tab, which is asleep, to the front. Let go over the page, which is another
    # program's window, to see that RustySearch keeps the mouse until then.
    $corner = New-Object Win+Point; $null = [Win]::ClientToScreen($window, [ref]$corner)
    $top = $corner.Y + 20
    $null = [Win]::SetCursorPos($corner.X + 300, $top)
    Start-Sleep -Milliseconds 300
    [Win]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    foreach ($x in 280, 240, 200, 160, 120, 80) {
        $null = [Win]::SetCursorPos($corner.X + $x, $top)
        Start-Sleep -Milliseconds 50
    }
    # The page wakes up and takes the focus while its tab is still held.
    Start-Sleep 3
    Save-Screen 'dragging'
    $null = [Win]::SetCursorPos($corner.X + 80, $top + 300)
    Start-Sleep -Milliseconds 300
    [Win]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    # The new order is saved a few seconds later.
    Start-Sleep 5
    Save-Screen 'dropped'
    $session = Get-Content "$env:RUSTYSEARCH_DATA\session.json" -Raw | ConvertFrom-Json
    Assert 'The first tab' $session.tabs[0].url 'https://example.org/'
    Assert 'The active tab' $session.active 0

    # Click the other tab and the close button at the very top of the screen.
    Click ($right - 69) ($outer.Top + 20)
    Assert 'Maximised' ([Win]::IsZoomed($window)) $true
    Click 300 0
    Save-Screen 'top-edge'
    Click ([Windows.Forms.Screen]::PrimaryScreen.Bounds.Width - 1) 0
    if (-not $browser.WaitForExit(10000)) { throw 'the close button did not close RustySearch' }
    Assert 'Exit code' $browser.ExitCode 0
    # Which tab is active is only saved with the next change to the tabs, or on closing.
    $session = Get-Content "$env:RUSTYSEARCH_DATA\session.json" -Raw | ConvertFrom-Json
    Assert 'The active tab' $session.active 1

    # It comes back the way it was: maximised, with the same place to go back to.
    $browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log2.txt"
    $null = $browser.Handle
    for ($attempt = 0; $attempt -lt 60 -and $browser.MainWindowTitle -notlike '*RustySearch'; $attempt++) { Start-Sleep -Milliseconds 250; $browser.Refresh() }
    $window = $browser.MainWindowHandle
    Start-Sleep 1
    Assert 'Maximised after opening again' ([Win]::IsZoomed($window)) $true
    Save-Screen 'opened-again'
    $null = [Win]::ShowWindow($window, 9)
    Start-Sleep 1
    $again = New-Object Win+Rect; $null = [Win]::GetWindowRect($window, [ref]$again)
    foreach ($side in 'Left', 'Top', 'Right', 'Bottom') { Assert "$side of the window" $again.$side $outer.$side }
    $null = $browser.CloseMainWindow()
    if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close the second time' }

    # Closing it the moment it shows, while the web engine still starts, has to end it as well.
    for ($round = 1; $round -le 20; $round++) {
        $browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log3.txt"
        $null = $browser.Handle
        $watch = [Diagnostics.Stopwatch]::StartNew()
        do {
            if ($watch.Elapsed.TotalSeconds -gt 20) { throw "no window in round $round" }
            Start-Sleep -Milliseconds 5
            $window = [Win]::FindWindow('RustySearchWindow', [NullString]::Value)
        } until ($window -ne [IntPtr]::Zero -and [Win]::IsWindowVisible($window))
        # A little later each time, to meet different moments of the start.
        Start-Sleep -Milliseconds (15 * ($round - 1))
        $null = [Win]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $browser.WaitForExit(10000)) { Save-Screen 'stuck'; throw "RustySearch did not end in round $round" }
        if ($browser.ExitCode -ne 0) { throw "RustySearch ended with $($browser.ExitCode) in round $round" }
    }
    'It ended all 20 times it was closed right after opening'
}
finally {
    if (-not $browser.HasExited) { $browser.Kill() }
    Get-Content "$Output\log.txt", "$Output\log2.txt", "$Output\log3.txt" -ErrorAction SilentlyContinue
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
