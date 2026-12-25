param([string]$Program,[int]$Load)
$busy = @(1..8 | Where-Object { $_ -le $Load } | ForEach-Object { Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','while($true){}' })
Start-Sleep 5
$env:RUST_LOG='info'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333'
foreach ($i in 1..2) {
  $env:RUSTYSEARCH_DATA = "$PWD\data$i"; New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
  Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"block_ads":true}'
  $t = [Diagnostics.Stopwatch]::StartNew()
  $b = Start-Process $Program -PassThru -ArgumentList 'https://www.youtube.com/robots.txt' -RedirectStandardError "log$i.txt"
  node scripts/time.mjs $i $Load
  Get-Content log$i.txt | Select-String 'the ad blocker' | ForEach-Object { "RESULT load=$Load start=$i $($_.Line)" }
  if ($i -eq 1) { Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | ForEach-Object { $x = Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue; $kind = if ($_.CommandLine -match '--type=(\S+)') { $Matches[1] } else { 'main' }; if ($_.CommandLine -match 'extension-process') { $kind += '-extension' }; "RESULT load=$Load process $kind $($x.PriorityClass) cpu=$($x.CPU)" } }
  $null = $b.CloseMainWindow(); if (-not $b.WaitForExit(20000)) { $b.Kill() }
  Start-Sleep 2
}
$busy | Stop-Process -Force
