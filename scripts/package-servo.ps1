# Puts the Servo program in one folder with every library it loads.
param(
    [Parameter(Mandatory)][string]$Build,
    [Parameter(Mandatory)][string]$GStreamer,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
Copy-Item "$Build\rustysearch-servo.exe" $Output

# ANGLE, which draws through Direct3D. Its build puts the files in a folder with a random name.
foreach ($name in 'libEGL.dll', 'libGLESv2.dll') {
    $file = Get-ChildItem "$Build\build" -Recurse -Filter $name | Select-Object -First 1
    if (-not $file) { throw "$name was not built" }
    Copy-Item $file.FullName $Output
}

# The same GStreamer libraries that Servo ships for Windows.
$libraries = @(
    'gstbase-1.0-0.dll',
    'gstcontroller-1.0-0.dll',
    'gstnet-1.0-0.dll',
    'gstreamer-1.0-0.dll',
    'gstapp-1.0-0.dll',
    'gstaudio-1.0-0.dll',
    'gstfft-1.0-0.dll',
    'gstgl-1.0-0.dll',
    'gstpbutils-1.0-0.dll',
    'gstplay-1.0-0.dll',
    'gstriff-1.0-0.dll',
    'gstrtp-1.0-0.dll',
    'gstrtsp-1.0-0.dll',
    'gstsctp-1.0-0.dll',
    'gstsdp-1.0-0.dll',
    'gsttag-1.0-0.dll',
    'gstvideo-1.0-0.dll',
    'gstcodecparsers-1.0-0.dll',
    'gstplayer-1.0-0.dll',
    'gstwebrtc-1.0-0.dll',
    'gstwebrtcnice-1.0-0.dll',
    'avcodec-59.dll',
    'avfilter-8.dll',
    'avformat-59.dll',
    'avutil-57.dll',
    'bz2.dll',
    'ffi-7.dll',
    'gio-2.0-0.dll',
    'glib-2.0-0.dll',
    'gmodule-2.0-0.dll',
    'gobject-2.0-0.dll',
    'graphene-1.0-0.dll',
    'intl-8.dll',
    'libcrypto-1_1-x64.dll',
    'libjpeg-8.dll',
    'libogg-0.dll',
    'libpng16-16.dll',
    'libssl-1_1-x64.dll',
    'libvorbis-0.dll',
    'libvorbisenc-2.dll',
    'libwinpthread-1.dll',
    'nice-10.dll',
    'opus-0.dll',
    'orc-0.4-0.dll',
    'pcre2-8-0.dll',
    'swresample-4.dll',
    'theora-0.dll',
    'theoradec-1.dll',
    'theoraenc-1.dll',
    'z-1.dll'
)
foreach ($name in $libraries) { Copy-Item "$GStreamer\bin\$name" $Output }

# Servo loads exactly these plugins, and looks for them next to the program.
$packages = (cargo metadata --locked --format-version 1 | ConvertFrom-Json).packages
$servo = Split-Path ($packages | Where-Object { $_.name -eq 'servo' -and $_.version -eq '0.9.0' }).manifest_path
$lists = 'common.rs.in', 'windows.rs.in' | ForEach-Object { "$servo\gstreamer_plugin_lists\$_" }
$plugins = Get-Content $lists | Where-Object { $_ -match '^\s*"(\w+)"' } | ForEach-Object { $Matches[1] }
if ($plugins.Count -lt 20) { throw "found only $($plugins.Count) GStreamer plugins in Servo's list" }
foreach ($name in $plugins) { Copy-Item "$GStreamer\lib\gstreamer-1.0\$name.dll" $Output }

# The Visual C++ runtime, for computers that do not have it.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$studio = & $vswhere -latest -products * -property installationPath
$runtime = Get-ChildItem "$studio\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory | Select-Object -Last 1
Copy-Item "$runtime\*.dll" $Output
