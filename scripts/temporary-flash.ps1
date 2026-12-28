# Temporary: opens a maximised window many times over a coloured backdrop and counts white flashes.
param([Parameter(Mandatory)][string]$Program, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"auto_update":false}'
Invoke-WebRequest 'https://github.com/meloniexyz/RustySearch/releases/download/v0.3.7/RustySearchSetup.exe' -OutFile "$Output\old.exe"
Start-Process "$Output\old.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=$Output\old" -Wait
$old = (Get-ChildItem "$Output\old" -Recurse -Filter rustysearch.exe | Select-Object -First 1).FullName
Get-Process rustysearch -ErrorAction SilentlyContinue | Stop-Process
Set-Content "$Output\backdrop.ps1" @'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$form = New-Object Windows.Forms.Form
$form.FormBorderStyle = 'None'; $form.WindowState = 'Maximized'; $form.BackColor = [Drawing.Color]::FromArgb(0x20, 0x40, 0x60)
[Windows.Forms.Application]::Run($form)
'@
Add-Type @'
using System; using System.Collections.Generic; using System.Diagnostics; using System.Runtime.InteropServices; using System.Threading;
public static class Flash {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string name, string title);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, int message, IntPtr a, IntPtr b);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr w, int which, out int value, int size);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr w);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr w, IntPtr dc);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int which);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);
    public static IntPtr Window;
    static string Read(IntPtr dc, int x, int y) { uint p = GetPixel(dc, x, y); return string.Format("{0:x2}{1:x2}{2:x2}", p & 255, p >> 8 & 255, p >> 16 & 255); }
    public static string[] Watch(double seconds) {
        var watch = Stopwatch.StartNew();
        while (true) {
            if (watch.Elapsed.TotalSeconds > 30) throw new Exception("no window");
            int cloaked = 0;
            Window = FindWindow("RustySearchWindow", null);
            if (Window != IntPtr.Zero && IsWindowVisible(Window) && DwmGetWindowAttribute(Window, 14, out cloaked, 4) == 0 && cloaked == 0) break;
            Thread.Sleep(1);
        }
        int w = GetSystemMetrics(0), h = GetSystemMetrics(1);
        var seen = new List<string>(); string last = null; watch.Restart();
        IntPtr screen = GetDC(IntPtr.Zero);
        while (watch.Elapsed.TotalSeconds < seconds) {
            // The page area, then an empty part of the tab strip.
            string color = Read(screen, w / 2, h * 3 / 4) + "/" + Read(screen, w / 2, 12);
            if (color != last) seen.Add(color + " " + watch.ElapsedMilliseconds);
            last = color; Thread.Sleep(1);
        }
        ReleaseDC(IntPtr.Zero, screen);
        return seen.ToArray();
    }
}
'@
$null = [Flash]::SetProcessDPIAware()
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = $listener.LocalEndpoint.Port
function Test-Many($Name, $Exe, $Rounds) {
    $flashes = 0
    foreach ($round in 1..$Rounds) {
        Set-Content "$env:RUSTYSEARCH_DATA\session.json" "{`"tabs`":[{`"title`":`"Page`",`"url`":`"http://127.0.0.1:$port/`"}],`"active`":0}"
        Set-Content "$env:RUSTYSEARCH_DATA\window.json" '{"left":60,"top":60,"right":960,"bottom":660,"maximized":true}'
        $browser = Start-Process $Exe -PassThru -RedirectStandardError "$Output\log.txt"
        $null = $browser.Handle
        $seen = [Flash]::Watch(1.5)
        if ("$seen" -match 'f[a-f]f[a-f]f[a-f]') { $flashes++ }
        "$Name $round $($seen -join ', ')"
        $null = [Flash]::PostMessage([Flash]::Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $browser.WaitForExit(10000)) { $browser.Kill() }
    }
    "RESULT ${Name}: $flashes of $Rounds flashed"
}
Test-Many 'plain-new' $Program 25
Test-Many 'plain-old' $old 25
$backdrop = Start-Process pwsh -ArgumentList '-File', "`"$Output\backdrop.ps1`"" -PassThru -WindowStyle Hidden
Start-Sleep 4
Test-Many 'backdrop-new' $Program 25
Test-Many 'backdrop-old' $old 25
$backdrop.Kill()
