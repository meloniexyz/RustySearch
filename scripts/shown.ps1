# Waits for windows to show up, and closes them. For the scripts that measure.
Add-Type @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
public static class Shown {
    delegate bool Visit(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visit, IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out int value, int size);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, int message, IntPtr a, IntPtr b);
    // Asks every window of this process to close, as its close button does.
    public static void Close(int process) {
        EnumWindows((window, data) => {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == process && IsWindowVisible(window)) PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero);
            return true;
        }, IntPtr.Zero);
    }
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect area);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);
    // Waits until a window of this process shows this colour (0xBBGGRR) in its middle, on the screen
    // itself. So nothing may cover it.
    public static double WaitForColor(int process, uint color, Stopwatch since, int limit) {
        SetProcessDPIAware();
        IntPtr screen = GetDC(IntPtr.Zero);
        try {
            while (since.ElapsedMilliseconds < limit) {
                bool found = false;
                EnumWindows((window, data) => {
                    int owner;
                    GetWindowThreadProcessId(window, out owner);
                    Rect area;
                    if (owner != process || !IsWindowVisible(window) || !GetWindowRect(window, out area)) return true;
                    found = GetPixel(screen, (area.Left + area.Right) / 2, (area.Top + area.Bottom * 2) / 3) == color;
                    return !found;
                }, IntPtr.Zero);
                if (found) return since.Elapsed.TotalMilliseconds;
                Thread.Sleep(2);
            }
        }
        finally { ReleaseDC(IntPtr.Zero, screen); }
        throw new Exception("the page never showed on the screen");
    }
    // Waits for a window of this process that people can see, and returns how long after `since` it came.
    public static double Wait(int process, string title, Stopwatch since, int limit) {
        while (since.ElapsedMilliseconds < limit) {
            bool found = false;
            EnumWindows((window, data) => {
                int owner, cloaked = 0;
                GetWindowThreadProcessId(window, out owner);
                if (owner != process || !IsWindowVisible(window)) return true;
                DwmGetWindowAttribute(window, 14, out cloaked, 4);
                var text = new StringBuilder(300);
                GetWindowText(window, text, 300);
                found = cloaked == 0 && text.Length > 0 && text.ToString().Contains(title);
                return !found;
            }, IntPtr.Zero);
            if (found) return since.Elapsed.TotalMilliseconds;
            Thread.Sleep(5);
        }
        throw new Exception("no window with the title '" + title + "' came");
    }
}
'@
