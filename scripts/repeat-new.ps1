param([string]$Program,[int]$Load,[int]$Times)
$env:RUST_LOG='info'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333'
$busy = 1..$Load | Where-Object { $Load -gt 0 } | ForEach-Object { $p = Start-Process pwsh -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-Command','while($true){}'; $p.PriorityClass='AboveNormal'; $p }
foreach ($i in 1..$Times) {
  $env:RUSTYSEARCH_DATA = "$PWD\data$i"; New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
  Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"block_ads":true}'
  $b = Start-Process $Program -PassThru -ArgumentList 'https://www.youtube.com/' -RedirectStandardError "log$i.txt"
  $out = (node scripts/check-blocker.mjs 9333 on) -join ' '
  $code = $LASTEXITCODE
  $null = $b.CloseMainWindow(); $closed = $b.WaitForExit(20000); if (-not $closed) { $b.Kill() }
  $ready = (Select-String 'ad blocker|error|panic' "log$i.txt" | ForEach-Object Line) -join ' | '
  "RESULT load=$Load run=$i ok=$($code -eq 0) closed=$closed exit=$($b.ExitCode) :: $ready"
  if ($code -ne 0) { "RESULT   $out" }
  Start-Sleep 3
}
$busy | Stop-Process -Force
