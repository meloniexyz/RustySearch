# Installs RustySearch the way a person would, updates it while it runs, starts Servo from the
# installed copy, and uninstalls it.
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$app = "$env:LOCALAPPDATA\Programs\RustySearch"
$links = "$([Environment]::GetFolderPath('Programs'))\RustySearch.lnk", "$([Environment]::GetFolderPath('Desktop'))\RustySearch.lnk"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Save-Screen($Name) {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save("$Output\$Name.png")
}
function Wait-Until($What, $Seconds, [scriptblock]$Check) {
    for ($attempt = 0; $attempt -lt $Seconds * 4; $attempt++) {
        if (& $Check) { return }
        Start-Sleep -Milliseconds 250
    }
    Save-Screen 'failed'
    throw "waited $Seconds seconds, but not: $What"
}
function Get-Window($Name) {
    Get-Process $Name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like '*RustySearch' } | Select-Object -First 1
}
function Assert-Exit($What, $Process) {
    if (-not $Process.WaitForExit(180000)) { Save-Screen 'failed'; throw "$What did not finish" }
    if ($Process.ExitCode -ne 0) { throw "$What ended with code $($Process.ExitCode)" }
}

# By hand: one press of the Install button.
$setup = Start-Process $Installer -PassThru -ArgumentList "/LOG=`"$Output\install.txt`""
$null = $setup.Handle
Wait-Until 'the installer shows its window' 60 { Get-Process | Where-Object MainWindowTitle -eq 'RustySearch' }
Start-Sleep 2
Save-Screen '1-installer'
$window = Get-Process | Where-Object MainWindowTitle -eq 'RustySearch' | Select-Object -First 1
$null = (New-Object -ComObject WScript.Shell).AppActivate($window.Id)
[Windows.Forms.SendKeys]::SendWait('{ENTER}')
Start-Sleep 4
Save-Screen '2-installing'
Wait-Until 'RustySearch opens after installing' 180 { Get-Window rustysearch }
Assert-Exit 'the installer' $setup
Start-Sleep 5
Save-Screen '3-first-start'
foreach ($path in @("$app\rustysearch.exe", "$app\servo\rustysearch-servo.exe", "$app\ublock\manifest.json") + $links) {
    if (-not (Test-Path $path)) { throw "$path is missing" }
}

# Windows can offer it as the default browser.
$known = Get-ItemPropertyValue 'HKCU:\Software\RegisteredApplications' RustySearch
$page = Get-ItemPropertyValue "HKCU:\$known\URLAssociations" https
$command = Get-ItemPropertyValue "HKCU:\Software\Classes\$page\shell\open\command" '(default)'
if ($command -ne "`"$app\rustysearch.exe`" `"%1`"") { throw "links would open with $command" }

# The usual icon is named as well, or Windows would go on showing the one of an older version.
function Get-LinkIcon($Link) { (New-Object -ComObject WScript.Shell).CreateShortcut($Link).IconLocation }
foreach ($link in $links) {
    Wait-Until "$link has the usual icon" 10 { (Get-LinkIcon $link) -eq "$app\rustysearch.exe,-1" }
}

# An update closes the running copy by itself.
$setup = Start-Process $Installer -PassThru -ArgumentList '/VERYSILENT', "/LOG=`"$Output\update.txt`""
$null = $setup.Handle
Assert-Exit 'the update' $setup
if (Get-Window rustysearch) { throw 'the update left the old copy running' }

# Another browser is the default here, so a bar offers to change that. Its cross turns it off for good.
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Pointer {
    public struct Point { public int X, Y; }
    public struct Area { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool paint);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out Area a);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(int flags, int x, int y, int data, IntPtr extra);
}
'@
$null = [Pointer]::SetProcessDPIAware()
# The bar at half the width of the window, where it has no text.
function Test-Bar {
    $image = New-Object Drawing.Bitmap 1, 1
    [Drawing.Graphics]::FromImage($image).CopyFromScreen($corner.X + $size.Right / 2 + 100, $corner.Y + 103, 0, 0, $image.Size)
    $color = $image.GetPixel(0, 0)
    $color.R -eq 219 -and $color.G -eq 58 -and $color.B -eq 134
}
$settings = "$env:RUSTYSEARCH_DATA\settings.json"
[IO.File]::WriteAllText($settings, '{"welcomed":true,"accent":"pink"}')
$browser = Start-Process "$app\rustysearch.exe" -PassThru
$null = $browser.Handle
Wait-Until 'RustySearch opens again' 60 { Get-Window rustysearch }
Start-Sleep 3
$window = (Get-Window rustysearch).MainWindowHandle
# The usual size does not fit on the screen of GitHub's machines.
$null = [Pointer]::MoveWindow($window, 40, 40, 940, 660, $true)
$null = [Pointer]::SetForegroundWindow($window)
Start-Sleep 1
$corner = New-Object Pointer+Point
$null = [Pointer]::ClientToScreen($window, [ref]$corner)
$size = New-Object Pointer+Area
$null = [Pointer]::GetClientRect($window, [ref]$size)
"The window is $($size.Right) by $($size.Bottom), at $($corner.X), $($corner.Y)"
Wait-Until 'a pink bar warns about the default browser' 10 { Test-Bar }
Save-Screen '4-not-default'
$null = [Pointer]::SetCursorPos($corner.X + $size.Right - 24, $corner.Y + 103)
Start-Sleep -Milliseconds 300
[Pointer]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
Start-Sleep -Milliseconds 80
[Pointer]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
Wait-Until 'the default browser warning is dismissed' 10 { (Get-Content $settings -Raw | ConvertFrom-Json).default_warning -eq $false }
Wait-Until 'the bar is gone' 10 { -not (Test-Bar) }
Save-Screen '5-dismissed'
$null = (Get-Window rustysearch).CloseMainWindow()
Assert-Exit 'RustySearch' $browser

# The installed copy finds its Servo program. The update made the shortcuts anew, so they need the chosen
# icon again. The copy on the taskbar stands in for a pinned one.
$pins = "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
New-Item -ItemType Directory -Force $pins | Out-Null
Copy-Item $links[0] "$pins\RustySearch.lnk"
[IO.File]::WriteAllText("$env:RUSTYSEARCH_DATA\settings.json", '{"default_engine":"servo","welcomed":true,"app_icon":"night-dunes"}')
Start-Process "$app\rustysearch.exe"
Wait-Until 'Servo starts' 60 { Get-Window rustysearch-servo }
Start-Sleep 5
Save-Screen '6-servo'
foreach ($link in $links + "$pins\RustySearch.lnk") {
    Wait-Until "$link has the chosen icon" 10 { (Get-LinkIcon $link) -eq "$app\rustysearch.exe,-7" }
}
Remove-Item "$pins\RustySearch.lnk"

# Uninstalling closes it too. The uninstaller continues in a copy of itself, so wait for the files.
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', "/LOG=`"$Output\uninstall.txt`""
Wait-Until 'the program folder is gone' 60 { -not (Test-Path $app) }
foreach ($link in $links) { if (Test-Path $link) { throw "$link was left behind" } }
if (Get-Window rustysearch-servo) { throw 'RustySearch still runs' }
if ((Test-Path "HKCU:\$known") -or (Test-Path "HKCU:\Software\Classes\$page")) { throw 'the registry was not cleaned up' }
if (-not (Test-Path "$env:RUSTYSEARCH_DATA\settings.json")) { throw 'the settings are gone' }
'Installed, updated, started and uninstalled.'
