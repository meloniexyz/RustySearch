# Installs RustySearch the way a person would, updates it while it runs, starts Servo from the
# installed copy, and uninstalls it.
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path
$env:RUSTYSEARCH_DATA = Join-Path $Output 'data'
$app = "$env:LOCALAPPDATA\Programs\RustySearch"
$links = "$([Environment]::GetFolderPath('Programs'))\RustySearch.lnk", "$([Environment]::GetFolderPath('Desktop'))\RustySearch.lnk"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

function Save-Screen($Name) {
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save("$Output\$Name.png")
}
function Wait-Until($What, $Seconds, [scriptblock]$Check) {
    for ($attempt = 0; $attempt -lt $Seconds * 4; $attempt++) {
        if (& $Check) { return }
        Start-Sleep -Milliseconds 250
    }
    Save-Screen 'failed'
    throw "waited $Seconds seconds, but not: $What"
}
function Get-Window($Name) {
    Get-Process $Name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -like '*RustySearch' } | Select-Object -First 1
}
function Assert-Exit($What, $Process) {
    if (-not $Process.WaitForExit(180000)) { Save-Screen 'failed'; throw "$What did not finish" }
    if ($Process.ExitCode -ne 0) { throw "$What ended with code $($Process.ExitCode)" }
}

# By hand: one press of the Install button.
$setup = Start-Process $Installer -PassThru -ArgumentList "/LOG=`"$Output\install.txt`""
$null = $setup.Handle
Wait-Until 'the installer shows its window' 60 { Get-Process | Where-Object MainWindowTitle -eq 'RustySearch' }
Start-Sleep 2
Save-Screen '1-installer'
$window = Get-Process | Where-Object MainWindowTitle -eq 'RustySearch' | Select-Object -First 1
$null = (New-Object -ComObject WScript.Shell).AppActivate($window.Id)
[Windows.Forms.SendKeys]::SendWait('{ENTER}')
Start-Sleep 4
Save-Screen '2-installing'
Wait-Until 'RustySearch opens after installing' 180 { Get-Window rustysearch }
Assert-Exit 'the installer' $setup
Start-Sleep 5
Save-Screen '3-first-start'
foreach ($path in @("$app\rustysearch.exe", "$app\servo\rustysearch-servo.exe", "$app\ublock\manifest.json") + $links) {
    if (-not (Test-Path $path)) { throw "$path is missing" }
}

# In a signed installer, everything of ours is signed by the same publisher.
$publisher = Get-AuthenticodeSignature $Installer
if ($publisher.Status -ne 'NotSigned') {
    foreach ($path in "$app\rustysearch.exe", "$app\servo\rustysearch-servo.exe", "$app\unins000.exe") {
        $signature = Get-AuthenticodeSignature $path
        if ($signature.Status -ne $publisher.Status -or $signature.SignerCertificate.Thumbprint -ne $publisher.SignerCertificate.Thumbprint) {
            throw "$path has another signature than the installer: $($signature.Status)"
        }
    }
    "Signed by $($publisher.SignerCertificate.Subject): $($publisher.Status)"
}

# Windows can offer it as the default browser.
$known = Get-ItemPropertyValue 'HKCU:\Software\RegisteredApplications' RustySearch
$page = Get-ItemPropertyValue "HKCU:\$known\URLAssociations" https
$command = Get-ItemPropertyValue "HKCU:\Software\Classes\$page\shell\open\command" '(default)'
if ($command -ne "`"$app\rustysearch.exe`" `"%1`"") { throw "links would open with $command" }

# The usual icon is named as well, or Windows would go on showing the one of an older version.
function Get-LinkIcon($Link) { (New-Object -ComObject WScript.Shell).CreateShortcut($Link).IconLocation }
foreach ($link in $links) {
    Wait-Until "$link has the usual icon" 10 { (Get-LinkIcon $link) -eq "$app\rustysearch.exe,-1" }
}

# An update closes the running copy by itself.
$setup = Start-Process $Installer -PassThru -ArgumentList '/VERYSILENT', "/LOG=`"$Output\update.txt`""
$null = $setup.Handle
Assert-Exit 'the update' $setup
if (Get-Window rustysearch) { throw 'the update left the old copy running' }

# The installed copy finds its Servo program. The update made the shortcuts anew, so they need the chosen
# icon again. The copy on the taskbar stands in for a pinned one.
$pins = "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
New-Item -ItemType Directory -Force $pins | Out-Null
Copy-Item $links[0] "$pins\RustySearch.lnk"
[IO.File]::WriteAllText("$env:RUSTYSEARCH_DATA\settings.json", '{"default_engine":"servo","welcomed":true,"app_icon":"night-dunes"}')
Start-Process "$app\rustysearch.exe"
Wait-Until 'Servo starts' 60 { Get-Window rustysearch-servo }
Start-Sleep 5
Save-Screen '4-servo'
foreach ($link in $links + "$pins\RustySearch.lnk") {
    Wait-Until "$link has the chosen icon" 10 { (Get-LinkIcon $link) -eq "$app\rustysearch.exe,-7" }
}
Remove-Item "$pins\RustySearch.lnk"

# Uninstalling closes it too. The uninstaller continues in a copy of itself, so wait for the files.
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', "/LOG=`"$Output\uninstall.txt`""
Wait-Until 'the program folder is gone' 60 { -not (Test-Path $app) }
foreach ($link in $links) { if (Test-Path $link) { throw "$link was left behind" } }
if (Get-Window rustysearch-servo) { throw 'RustySearch still runs' }
if ((Test-Path "HKCU:\$known") -or (Test-Path "HKCU:\Software\Classes\$page")) { throw 'the registry was not cleaned up' }
if (-not (Test-Path "$env:RUSTYSEARCH_DATA\settings.json")) { throw 'the settings are gone' }
'Installed, updated, started and uninstalled.'
