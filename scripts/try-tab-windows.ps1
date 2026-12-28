# Pulls tabs out into their own windows and drops them back, with tabs at the top and at the side. The
# page must stay alive on the way. It leaves other copies of RustySearch alone, and stops when somebody
# else moves the mouse.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$env:RUSTYSEARCH_INSTANCE = 'tab-windows'
$env:RUST_LOG = 'info'
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
# Counts in its title, and would start again if it was loaded again.
$counter = 'data:text/html,<title>0</title><script>setInterval(()=>document.title=+document.title+1,100)</script>'

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Win {
    public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool paint);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr w, StringBuilder text, int length);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, int message, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point p);
    [DllImport("user32.dll")] public static extern void mouse_event(int flags, int x, int y, int data, IntPtr extra);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr w, int which);
    public static IntPtr At(int x, int y) { return GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2); }
    public static IntPtr[] All() {
        var found = new List<IntPtr>();
        var next = IntPtr.Zero;
        while ((next = FindWindowEx(IntPtr.Zero, next, "RustySearchWindow.tab-windows", null)) != IntPtr.Zero)
            if (IsWindowVisible(next)) found.Add(next);
        return found.ToArray();
    }
    public static string Title(IntPtr w) {
        var text = new StringBuilder(500);
        GetWindowText(w, text, 500);
        return text.ToString();
    }
}
'@
$null = [Win]::SetProcessDPIAware()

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
    Save-Screen 'stuck'
    foreach ($window in [Win]::All()) { "A window: $([Win]::Title($window))" }
    throw "timed out: $What"
}
function Get-Corner($Window) {
    $corner = New-Object Win+Point
    $null = [Win]::ClientToScreen($Window, [ref]$corner)
    $corner
}
function Get-Count($Window) {
    if ([Win]::Title($Window) -match '^(\d+) - ') { [int]$Matches[1] } else { -1 }
}
function Get-Counter { [Win]::All() | Where-Object { (Get-Count $_) -ge 0 } | Select-Object -First 1 }
function Get-Session { Get-Content "$env:RUSTYSEARCH_DATA\session.json" -Raw | ConvertFrom-Json }
# Moves the mouse, unless it is not where this left it.
function Move-Mouse($X, $Y) {
    if ($script:mouse) {
        $now = New-Object Win+Point
        $null = [Win]::GetCursorPos([ref]$now)
        if ([Math]::Abs($now.X - $mouse.X) + [Math]::Abs($now.Y - $mouse.Y) -gt 4) { throw 'somebody else moved the mouse' }
    }
    $null = [Win]::SetCursorPos($X, $Y)
    $script:mouse = New-Object Win+Point
    $null = [Win]::GetCursorPos([ref]$script:mouse)
}
# Holds the mouse button down at the first point, and lets go at the last one.
function Drag($FromX, $FromY, $ToX, $ToY, $Picture) {
    Move-Mouse $FromX $FromY
    Start-Sleep -Milliseconds 300
    [Win]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 100
    $steps = 30
    for ($step = 1; $step -le $steps; $step++) {
        Move-Mouse ($FromX + ($ToX - $FromX) * $step / $steps) ($FromY + ($ToY - $FromY) * $step / $steps)
        Start-Sleep -Milliseconds 50
    }
    Start-Sleep -Milliseconds 500
    if ($Picture) {
        Save-Screen $Picture
        if ([Win]::At($ToX, $ToY) -ne (Get-Counter)) { throw 'the window of the held tab is behind another one' }
    }
    [Win]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep 1
}
# The pointer moves up to 11 pixels at a time, and can do so just before Windows starts to move the window.
function Assert-Near($What, $Actual, $Expected) {
    if ([Math]::Abs($Actual - $Expected) -gt 12) { Save-Screen 'wrong-place'; throw "$What is $Actual, not $Expected" }
    "$What is $Actual"
}

try {
    foreach ($side in $false, $true) {
        $name = if ($side) { 'side' } else { 'top' }
        "Tabs at the $name"
        @{ welcomed = $true; vertical_tabs = $side } | ConvertTo-Json | Set-Content "$env:RUSTYSEARCH_DATA\settings.json"
        $tabs = @{ title = ''; url = $counter }, @{ title = 'Example'; url = 'https://example.com/' }
        @{ tabs = $tabs; active = 0 } | ConvertTo-Json -Depth 5 | Set-Content "$env:RUSTYSEARCH_DATA\session.json"
        Remove-Item "$env:RUSTYSEARCH_DATA\window.json" -ErrorAction SilentlyContinue
        # Where the middle of the first tab is.
        $tabX = if ($side) { 110 } else { 118 }
        $tabY = if ($side) { 69 } else { 23 }

        $browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log-$name.txt"
        $null = $browser.Handle
        Wait-Until 'the page counts' { $window = Get-Counter; $window -and (Get-Count $window) -ge 10 }
        $first = Get-Counter
        $null = [Win]::MoveWindow($first, 40, 40, 760, 500, $true)
        $null = [Win]::SetForegroundWindow($first)
        Start-Sleep 1
        Save-Screen "$name-before"

        $before = Get-Count $first
        $corner = Get-Corner $first
        $dropX = $corner.X + 420
        $dropY = $corner.Y + 200
        Drag ($corner.X + $tabX) ($corner.Y + $tabY) $dropX $dropY "$name-pulling"
        Wait-Until 'the tab has a window of its own' { [Win]::All().Count -eq 2 }
        $second = Get-Counter
        if ($second -eq $first) { throw 'the tab stayed in its window' }
        $after = Get-Count $second
        if ($after -le $before) { throw "the page went from $before to $after, so it was loaded again" }
        "The page counted from $before to $after"
        $corner = Get-Corner $second
        Assert-Near 'The tab across' ($corner.X + $tabX) $dropX
        Assert-Near 'The tab down' ($corner.Y + $tabY) $dropY
        Wait-Until 'the other tab shows in the first window' { [Win]::Title($first) -like 'Example Domain - *' }
        Save-Screen "$name-two-windows"
        Wait-Until 'both windows are saved' { $session = Get-Session; @($session.tabs).Count -eq 1 -and @($session.others).Count -eq 1 }

        # Drop it on the tabs of the first window, after the one that is there.
        $before = Get-Count $second
        $to = Get-Corner $first
        $dropX = $to.X + $(if ($side) { 110 } else { 400 })
        $dropY = $to.Y + $(if ($side) { 300 } else { 20 })
        Drag ($corner.X + $tabX) ($corner.Y + $tabY) $dropX $dropY
        Wait-Until 'the tab is back' { [Win]::All().Count -eq 1 }
        Wait-Until 'the page goes on counting' { (Get-Count $first) -gt $before }
        Wait-Until 'one window is saved' {
            $session = Get-Session
            @($session.tabs).Count -eq 2 -and $session.tabs[1].url -like 'data:*' -and $session.active -eq 1
        }
        Save-Screen "$name-back"

        # Both windows come back after a crash.
        $corner = Get-Corner $first
        $x = $corner.X + $(if ($side) { 110 } else { 338 })
        $y = $corner.Y + $(if ($side) { 105 } else { 23 })
        Drag $x $y ($corner.X + 420) ($corner.Y + 200)
        Wait-Until 'the tab is out again' { [Win]::All().Count -eq 2 }
        Wait-Until 'both windows are saved again' { @((Get-Session).others).Count -eq 1 }
        $browser.Kill()
        $browser.WaitForExit()
        Start-Sleep 2
        $browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log-$name-again.txt"
        $null = $browser.Handle
        Wait-Until 'both windows come back' { [Win]::All().Count -eq 2 }
        Wait-Until 'their pages open' { (Get-Counter) -and ([Win]::All() | Where-Object { [Win]::Title($_) -like 'Example Domain - *' }) }
        # An empty page area and the counting page have this colour. The other page has one of its own.
        $empty = [Drawing.Color]::FromArgb(12, 12, 12).ToArgb()
        Wait-Until 'the page in the other window is drawn' {
            $other = [Win]::All() | Where-Object { [Win]::Title($_) -like 'Example Domain - *' }
            $null = [Win]::SetForegroundWindow($other)
            $corner = Get-Corner $other
            $image = New-Object Drawing.Bitmap 1, 1
            [Drawing.Graphics]::FromImage($image).CopyFromScreen($corner.X + 700, $corner.Y + 450, 0, 0, $image.Size)
            $image.GetPixel(0, 0).ToArgb() -ne $empty
        }
        Save-Screen "$name-again"

        # Closing one window leaves the other, and closing that one ends RustySearch.
        $null = [Win]::PostMessage((Get-Counter), 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        Wait-Until 'one window is left' { [Win]::All().Count -eq 1 }
        Start-Sleep 1
        $null = [Win]::PostMessage([Win]::All()[0], 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $browser.WaitForExit(10000)) { throw 'RustySearch did not close' }
        if ($browser.ExitCode -ne 0) { throw "RustySearch ended with $($browser.ExitCode)" }
    }
}
finally {
    [Win]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
    if (-not $browser.HasExited) { $browser.Kill() }
    Get-Content "$Output\log-*.txt" -ErrorAction SilentlyContinue
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item Env:RUSTYSEARCH_INSTANCE
}
