# Unpacks the GStreamer build that Servo 0.9 is made for.
param([Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = 'Stop'
$source = 'https://github.com/servo/servo-build-deps/releases/download/msvc-deps'
foreach ($name in 'gstreamer-1.0-msvc-x86_64-1.22.8.msi', 'gstreamer-1.0-devel-msvc-x86_64-1.22.8.msi') {
    $file = Join-Path ([IO.Path]::GetTempPath()) $name
    Invoke-WebRequest "$source/$name" -OutFile $file
    $run = Start-Process msiexec.exe -Wait -PassThru -ArgumentList '/a', "`"$file`"", "TARGETDIR=$Folder", '/qn'
    if ($run.ExitCode -ne 0) { throw "msiexec failed for $name with $($run.ExitCode)" }
    Remove-Item $file
}
if (-not (Test-Path "$Folder\gstreamer\1.0\msvc_x86_64\lib\pkgconfig\gobject-2.0.pc")) {
    throw "GStreamer did not end up in $Folder"
}
