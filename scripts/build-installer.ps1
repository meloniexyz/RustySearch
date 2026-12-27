# Builds the installer from dist\RustySearch. When it will be signed, this runs twice: first with -Collect,
# which only gathers the programs that need a signature, then with -Signed, once they have one.
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Collect,
    [string]$Signed
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
$dist = 'dist\RustySearch'
$uninstallers = "$PWD\uninstaller"
$options = '/Q', "/DVersion=$Version", '/Odist', 'installer\rustysearch.iss'

if ($Collect) {
    New-Item -ItemType Directory -Force $Collect | Out-Null
    # Inno Setup writes the uninstaller here, then stops because it has no signature yet.
    & $iscc "/DUninstallers=$uninstallers" @options
    $uninstaller = Get-Item "$uninstallers\uninst-*.e32"
    Copy-Item $uninstaller "$Collect\uninstall.exe"
    Copy-Item "$dist\rustysearch.exe", "$dist\servo\rustysearch-servo.exe" $Collect
    exit 0
}
if ($Signed) {
    Copy-Item "$Signed\uninstall.exe" (Get-Item "$uninstallers\uninst-*.e32")
    Copy-Item "$Signed\rustysearch.exe" $dist
    Copy-Item "$Signed\rustysearch-servo.exe" "$dist\servo"
    $options = @("/DUninstallers=$uninstallers") + $options
}
& $iscc @options
if ($LASTEXITCODE -ne 0) { throw "Inno Setup ended with code $LASTEXITCODE" }
