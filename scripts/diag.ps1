param([string]$Program)
$env:RUST_LOG='info'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333'
foreach ($i in 1..5) {
  $env:RUSTYSEARCH_DATA = "$PWD\data$i"; New-Item -ItemType Directory -Force $env:RUSTYSEARCH_DATA | Out-Null
  Set-Content "$env:RUSTYSEARCH_DATA\settings.json" '{"welcomed":true,"block_ads":true}'
  $b = Start-Process $Program -PassThru -ArgumentList 'https://www.youtube.com/' -RedirectStandardError "log$i.txt"
  node scripts/diag.mjs 4 $i
  Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Select-Object -First 1 | ForEach-Object { if ($i -eq 1) { "RESULT version $($_.ExecutablePath)" } }
  $null = $b.CloseMainWindow(); if (-not $b.WaitForExit(20000)) { $b.Kill() }
  Start-Sleep 2
}
