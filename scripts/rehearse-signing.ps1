# Stands in for SignPath in pull requests: signs programs with a certificate that is made on the spot and
# that nobody trusts. It shows that signed programs still install, update and uninstall.
param(
    [Parameter(Mandatory)][string]$From,
    [Parameter(Mandatory)][string]$To
)
$ErrorActionPreference = 'Stop'
$store = 'Cert:\CurrentUser\My'
$subject = 'CN=RustySearch signing rehearsal'
if (-not (Get-ChildItem $store | Where-Object Subject -eq $subject)) {
    $null = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject -CertStoreLocation $store
}
$certificate = Get-ChildItem $store | Where-Object Subject -eq $subject | Select-Object -First 1

New-Item -ItemType Directory -Force $To | Out-Null
foreach ($file in Get-ChildItem $From -Filter *.exe) {
    $copy = Copy-Item $file.FullName $To -PassThru
    $null = Set-AuthenticodeSignature $copy.FullName $certificate -HashAlgorithm SHA256
    $signature = Get-AuthenticodeSignature $copy.FullName
    if ($signature.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) { throw "$($file.Name) was not signed" }
    # SignPath only signs programs that carry this name and version.
    $info = $copy.VersionInfo
    "Signed $($file.Name): product '$($info.ProductName)', version '$($info.ProductVersion)'"
}
