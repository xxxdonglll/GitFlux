# Build first using prepare.ps1. Only this step can access the signing key.
param([string]$OutputDirectory='dist/stable')
$ErrorActionPreference='Stop'
Push-Location (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
try {
    $key = $env:GITFLUX_SIGNING_KEY
    $env:GITFLUX_SIGNING_KEY=$null
    if (!$key) {
        if ($env:CI) { throw 'Missing signing key' }
        $file = Join-Path $env:LOCALAPPDATA 'GitFluxPublishing\stable-key.dpapi'
        $key = Get-Content -Raw -LiteralPath $file | ConvertTo-SecureString | ConvertFrom-SecureString -AsPlainText
    }
    $out=(New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName
    if (Get-ChildItem $out -Force) {throw 'Use an empty output directory'}
    # Keep the update button visible in the fixed-height 0.14.4 dialog.
    $key | & target/release/flux-release.exe target/payload target/release/gitflux-bootstrap.exe $out "$PSScriptRoot/update-notes.md"
    if ($LASTEXITCODE) { throw 'Release verification failed' }
    $assets=Get-ChildItem -LiteralPath $out -File | Sort-Object Name
    if ($assets.Count -ne 4) { throw 'Missing assets' }
    $assets | ForEach-Object {"$((Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant())  $($_.Name)"} |
        Set-Content -LiteralPath "$out/SHA256SUMS.txt" -Encoding ascii
    Get-Content -LiteralPath "$out/SHA256SUMS.txt"
} finally { $key=$null; Pop-Location }
