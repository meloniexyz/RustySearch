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

# One of its rules blocks YouTube's made-up video addresses by their expiry time, and takes every time after
# 15 January 2027 for made up. This lets the times until 2030 through. Check if it is still needed when
# moving to a newer version.
$rules = "$Output\rulesets\regex\ublock-filters.json"
$old = 'expire=(?:[02-9]\\d+|1[1-68-9]\\d+|17[1-7]\\d+)&'
$new = 'expire=(?:[02-9]\\d+|1[1-69]\\d+|17[1-7]\\d+)&'
$text = [IO.File]::ReadAllText($rules)
if (-not $text.Contains($old)) { throw 'the rule for the expiry time of YouTube videos has changed' }
[IO.File]::WriteAllText($rules, $text.Replace($old, $new))

# The ad blocker keeps such rules in its own memory, and only reads them again when its version changes.
$manifest = "$Output\manifest.json"
$parts = $version.Split('.')
$changed = "$($parts[0]).$($parts[1]).$([int]$parts[2] + 1)"
$text = [IO.File]::ReadAllText($manifest)
if (-not $text.Contains("`"version`": `"$version`"")) { throw 'manifest.json has another version' }
[IO.File]::WriteAllText($manifest, $text.Replace("`"version`": `"$version`"", "`"version`": `"$changed`""))
