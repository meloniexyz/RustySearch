# Prints the memory of every process of one RustySearch, as JSON. In MB, as Task Manager shows it.
param([Parameter(Mandatory)][uint32]$Id)
$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CommandLine
$family = @{ $Id = 'itself' }
do {
    $before = $family.Count
    foreach ($one in $all) {
        if ($family[$one.ParentProcessId] -and -not $family[$one.ProcessId]) {
            $kind = if ($one.CommandLine -match '--type=(\S+)') { $Matches[1] } else { 'browser' }
            if ($one.CommandLine -match '--utility-sub-type=(\w+)') { $kind = $Matches[1] }
            if ($one.CommandLine -match '--extension-process') { $kind = 'extension' }
            $family[$one.ProcessId] = $kind
        }
    }
} while ($family.Count -ne $before)
$list = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Property IDProcess, WorkingSetPrivate, PrivateBytes, PercentProcessorTime |
    Where-Object { $family[$_.IDProcess] } | ForEach-Object {
        [pscustomobject]@{ id = $_.IDProcess; kind = $family[$_.IDProcess]; used = [math]::Round($_.WorkingSetPrivate / 1MB, 1); committed = [math]::Round($_.PrivateBytes / 1MB, 1); cpu = $_.PercentProcessorTime / 1e7 }
    }
ConvertTo-Json -Compress @($list)
