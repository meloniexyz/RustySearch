# Checks what the page area shows while RustySearch opens: dark until a page draws, and never a white
# flash. Pages without a background of their own turn white as soon as they show something.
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

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
public static class Opening {
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string name, string title);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr w, out Rect r);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, int message, IntPtr a, IntPtr b);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr w, int which, out int value, int size);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr w);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr w, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);

    public static IntPtr Window;

    // Waits for the window to be seen, then notes each colour in the middle of the page and when it came.
    public static string[] Watch(double seconds) {
        var watch = Stopwatch.StartNew();
        while (true) {
            if (watch.Elapsed.TotalSeconds > 30) throw new Exception("no window");
            int cloaked = 0;
            Window = FindWindow("RustySearchWindow", null);
            if (Window != IntPtr.Zero && IsWindowVisible(Window)
                && DwmGetWindowAttribute(Window, 14, out cloaked, 4) == 0 && cloaked == 0) break;
            Thread.Sleep(1);
        }
        Rect area;
        GetWindowRect(Window, out area);
        var seen = new List<string>();
        string last = null;
        watch.Restart();
        IntPtr screen = GetDC(IntPtr.Zero);
        while (watch.Elapsed.TotalSeconds < seconds) {
            uint pixel = GetPixel(screen, (area.Left + area.Right) / 2, area.Top + (area.Bottom - area.Top) * 3 / 4);
            string color = string.Format("{0:x2}{1:x2}{2:x2}", pixel & 255, pixel >> 8 & 255, pixel >> 16 & 255);
            if (color != last) seen.Add(color + " " + watch.ElapsedMilliseconds);
            last = color;
            Thread.Sleep(2);
        }
        ReleaseDC(IntPtr.Zero, screen);
        return seen.ToArray();
    }

    // Sends the start of a page and never its end. Says nothing at all if there is no start.
    public static int Serve(string start) {
        var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var thread = new Thread(() => {
            var open = new List<TcpClient>();
            while (true) {
                var client = listener.AcceptTcpClient();
                open.Add(client);
                if (start == "") continue;
                try {
                    var stream = client.GetStream();
                    stream.ReadTimeout = 500;
                    if (stream.Read(new byte[8192], 0, 8192) == 0) continue;
                    var bytes = Encoding.ASCII.GetBytes("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 1000000\r\n\r\n" + start);
                    stream.Write(bytes, 0, bytes.Length);
                } catch (IOException) { }
            }
        });
        thread.IsBackground = true;
        thread.Start();
        return ((IPEndPoint)listener.LocalEndpoint).Port;
    }
}
'@
$null = [Opening]::SetProcessDPIAware()

function Test-Opening($What, $Port, $Place, [bool]$White) {
    Set-Content "$env:RUSTYSEARCH_DATA\session.json" "{`"tabs`":[{`"title`":`"Page`",`"url`":`"http://127.0.0.1:$Port/`"}],`"active`":0}"
    Remove-Item "$env:RUSTYSEARCH_DATA\window.json" -ErrorAction SilentlyContinue
    if ($Place) { Set-Content "$env:RUSTYSEARCH_DATA\window.json" $Place }
    $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $screen.Width, $screen.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    "Behind it: $($image.GetPixel($screen.Width / 2, $screen.Height * 3 / 4).Name)"
    $small = New-Object Drawing.Bitmap $image, 480, ([int](480 * $screen.Height / $screen.Width))
    $file = New-Object IO.MemoryStream
    $small.Save($file, [Drawing.Imaging.ImageFormat]::Png)
    "PICTURE $([Convert]::ToBase64String($file.ToArray()))"
    $browser = Start-Process $Program -PassThru -RedirectStandardError "$Output\log.txt"
    $null = $browser.Handle
    try {
        $seen = [Opening]::Watch(8)
        "${What}: $($seen -join ', ')"
        $null = [Opening]::PostMessage([Opening]::Window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $browser.WaitForExit(10000)) { throw "$What did not close" }
    }
    finally {
        if (-not $browser.HasExited) { $browser.Kill() }
        Get-Content "$Output\log.txt" -ErrorAction SilentlyContinue
    }
    if ($White) {
        if ($seen[-1] -notlike 'ffffff *') { throw "$What did not turn white" }
        # It was dark before.
        if ($seen[0] -like 'ffffff *') { throw "$What was white from the start" }
    }
    elseif ($seen -like 'f[a-f]f[a-f]f[a-f] *') { throw "$What flashed white" }
}

$normal = '{"left":60,"top":60,"right":960,"bottom":660,"maximized":false}'
$maximized = '{"left":60,"top":60,"right":960,"bottom":660,"maximized":true}'
$filler = "<!-- $('.' * 4000) -->"
$silent = [Opening]::Serve('')
try {
    Test-Opening 'The first start' $silent $null $false
    Test-Opening 'A normal window' $silent $normal $false
    Test-Opening 'A maximised window' $silent $maximized $false
    Test-Opening 'A slow plain page' ([Opening]::Serve("<!doctype html><title>Slow</title><p>Text</p>$filler")) $normal $true
    Test-Opening 'A slow dark page' ([Opening]::Serve("<!doctype html><title>Dark</title><style>body { background: #112233 }</style><p>Text</p>$filler")) $normal $false
    # Nothing listens on this port.
    Test-Opening 'A page that fails' 59999 $normal $false
}
finally {
    Remove-Item $env:RUSTYSEARCH_DATA -Recurse -Force -ErrorAction SilentlyContinue
}
