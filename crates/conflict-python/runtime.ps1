# Build time only. Pre-populate GITFLUX_RUNTIME_CACHE to build without network.
param([Parameter(Mandatory=$true)][string]$OutputDir)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
function Copy-VerifiedComponent([string]$Name, [string]$Uri, [string]$Digest) {
    $dest=Join-Path $OutputDir $Name
    if ((Test-Path -LiteralPath $dest) -and (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -eq $Digest) { return }
    if ($env:GITFLUX_RUNTIME_CACHE) {
        Copy-Item -LiteralPath (Join-Path $env:GITFLUX_RUNTIME_CACHE $Name) -Destination $dest -Force
    } else {
        Invoke-WebRequest -Uri $Uri -UseBasicParsing -OutFile $dest -TimeoutSec 120
    }
    if ((Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -ne $Digest) { throw "Runtime hash mismatch: $Name" }
}
Copy-VerifiedComponent 'python.zip' 'https://www.python.org/ftp/python/3.13.12/python-3.13.12-embed-amd64.zip' '76F238F606250C87C6BEAC75DCCD35EE99070A13490555936ABB6CB64ECCE3D0'
Copy-VerifiedComponent 'openpyxl.whl' 'https://files.pythonhosted.org/packages/c0/da/977ded879c29cbd04de313843e76868e6e13408a94ed6b987245dc7c8506/openpyxl-3.1.5-py2.py3-none-any.whl' '5282C12B107BFFEEF825F4617DC029AFAF41D0EA60823BBB665EF3079DC79DE2'
Copy-VerifiedComponent 'et_xmlfile.whl' 'https://files.pythonhosted.org/packages/c1/8b/5fe2cc11fee489817272089c4203e679c63b570a5aaeb18d852ae3cbba6a/et_xmlfile-2.0.0-py3-none-any.whl' '7A91720BC756843502C3B7504C77B8FE44217C85C537D85037F0F536151B2CAA'
