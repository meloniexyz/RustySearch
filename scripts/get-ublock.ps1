# Downloads uBlock Origin Lite and unpacks it next to the WebView2 program.
#
# Its filters only change with a new version, and YouTube changes often. To move to a newer one, take
# the version and the digest from https://github.com/uBlockOrigin/uBOL-home/releases.
param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
$version = '2026.1223.54'
$digest = '23786d6edc047dbb0705bfa23b1abaea564e0569baa8868599f858c35450ebb5'

$archive = Join-Path ([IO.Path]::GetTempPath()) 'ublock.zip'
Invoke-WebRequest "https://github.com/uBlockOrigin/uBOL-home/releases/download/$version/uBOLite_$version.chromium.zip" -OutFile $archive
$actual = (Get-FileHash $archive -Algorithm SHA256).Hash
if ($actual -ne $digest) { throw "uBlock Origin Lite has digest $actual, not $digest" }
Expand-Archive $archive $Output -Force
Remove-Item $archive
if (-not (Test-Path "$Output\manifest.json")) { throw 'the archive has no manifest.json' }
