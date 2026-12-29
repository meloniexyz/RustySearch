# Starts the installed RustySearch with an empty profile and without sound, and runs probe.mjs in it. Starts only
# after 10 idle minutes, and stops when someone uses the PC. Takes about 11 minutes.
param([string]$Output = "$PSScriptRoot\try")
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Input {
    struct Info { public uint Size, Time; }
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref Info info);
    [DllImport("kernel32.dll")] static extern uint GetTickCount();
    public static double Idle() {
        var info = new Info { Size = 8 };
        GetLastInputInfo(ref info);
        return unchecked(GetTickCount() - info.Time) / 1000.0;
    }
}
'@
$idle = [Input]::Idle()
if ($idle -lt 600) { "NOT STARTED: the PC was used $([math]::Round($idle)) seconds ago"; exit 2 }
if (Test-Path "$env:USERPROFILE\Desktop\ClientM-hitfix-test\PC-IN-USE.txt") { 'NOT STARTED: PC-IN-USE.txt is there'; exit 3 }
if (-not (Get-Command node -ErrorAction SilentlyContinue)) { 'NOT STARTED: node is missing'; exit 4 }
New-Item -ItemType Directory -Force "$Output\data" | Out-Null
$program = "$env:LOCALAPPDATA\Programs\RustySearch\rustysearch.exe"
"Installed: $((Get-Item $program).VersionInfo.ProductVersion)"
Set-Content "$Output\data\settings.json" '{"welcomed":true,"auto_update":false,"restore_tabs":false,"default_warning":false}'
$env:RUSTYSEARCH_DATA = "$Output\data"
$env:RUSTYSEARCH_INSTANCE = 'sound-probe'
$env:RUST_LOG = 'info,rustysearch=debug'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333 --mute-audio --autoplay-policy=no-user-gesture-required --disable-features=CalculateNativeWinOcclusion'
$browser = Start-Process $program -PassThru -ArgumentList '--engine', 'webview2', 'https://www.youtube.com/watch?v=aqz-KE-bpKQ' -RedirectStandardError "$Output\log.txt"
$null = $browser.Handle
$work = Start-Process node -PassThru -WindowStyle Hidden -ArgumentList "`"$PSScriptRoot\probe.mjs`"", 9333, $browser.Id, "`"$program`"" -RedirectStandardOutput "$Output\out.txt" -RedirectStandardError "$Output\errors.txt"
$null = $work.Handle
$clock = [Diagnostics.Stopwatch]::StartNew()
while (-not $work.HasExited) {
    Start-Sleep 2
    if ([Input]::Idle() -lt 4) { 'STOPPED: someone uses the PC'; break }
    if ($clock.Elapsed.TotalMinutes -gt 20) { 'STOPPED: it took too long'; break }
}
if (-not $work.HasExited) { $work.Kill() }
$null = $browser.CloseMainWindow()
if (-not $browser.WaitForExit(10000)) {
    # Ends only what this script started.
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
    $family = @{ [uint32]$browser.Id = $true }
    do {
        $before = $family.Count
        foreach ($one in $all) { if ($family[$one.ParentProcessId]) { $family[$one.ProcessId] = $true } }
    } while ($family.Count -ne $before)
    $family.Keys | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
}
Get-Content "$Output\out.txt", "$Output\errors.txt"
Select-String -Path "$Output\log.txt" -Pattern 'stands still', 'rests', 'could not' | ForEach-Object Line
