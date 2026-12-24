param([string]$Label, [string]$Exe, [string[]]$Arguments, [string]$Flags = '', [string[]]$Names, [int]$Settle = 22, [int]$Window = 10)
$ErrorActionPreference = 'Stop'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $Flags
$env:RUSTYSEARCH_DATA = Join-Path $env:RUNNER_TEMP ("d" + [guid]::NewGuid().ToString('N'))
$p = Start-Process $Exe -PassThru -ArgumentList $Arguments
Start-Sleep $Settle
function Snap {
    $ws = @{}; Get-CimInstance Win32_PerfRawData_PerfProc_Process | ForEach-Object { $ws[[int]$_.IDProcess] = $_.WorkingSetPrivate }
    $cl = @{}; Get-CimInstance Win32_Process | ForEach-Object { $cl[[int]$_.ProcessId] = $_.CommandLine }
    Get-Process $Names -ErrorAction SilentlyContinue | ForEach-Object {
        $c = $cl[$_.Id]; $t = if ($c -match '--type=(\S+)') { $Matches[1] } else { 'main' }
        if ($c -match '--utility-sub-type=(\S+)') { $t = $Matches[1].Split('.')[-1] }
        if ($_.ProcessName -eq 'rustysearch') { $t = 'rustysearch' }
        if ($c -match '--extension-process') { $t = 'extension' }
        [pscustomobject]@{ Id = $_.Id; Type = $t; MB = $ws[$_.Id] / 1MB; Cpu = $_.TotalProcessorTime.TotalSeconds }
    }
}
$a = Snap; $t0 = Get-Date
Start-Sleep $Window
$b = Snap; $dt = ((Get-Date) - $t0).TotalSeconds
$old = @{}; $a | ForEach-Object { $old[$_.Id] = $_.Cpu }
$rows = $b | ForEach-Object { [pscustomobject]@{ Type = $_.Type; MB = $_.MB; Cpu = 100 * ($_.Cpu - ($old[$_.Id] ?? 0)) / $dt } }
$detail = ($rows | Sort-Object MB -Descending | ForEach-Object { '{0} {1:N0}/{2:N0}%' -f $_.Type, $_.MB, $_.Cpu }) -join ', '
"RESULT {0} | {1:N0} MB | {2:N0}% of a core | {3} proc | {4}" -f $Label, ($rows.MB | Measure-Object -Sum).Sum, ($rows.Cpu | Measure-Object -Sum).Sum, @($rows).Count, $detail
if ($env:SHOTS) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $s = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object Drawing.Bitmap $s.Width, $s.Height
    [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
    $k = New-Object Drawing.Bitmap $i, ([int]($s.Width * .6)), ([int]($s.Height * .6))
    $m = New-Object IO.MemoryStream; $k.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
    "SHOT $($Label -replace '\W+','_') " + [Convert]::ToBase64String($m.ToArray())
}
Get-Process $Names -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep 2
