# Run with PowerShell 7 on Windows x64. Build the local preview only.
param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Push-Location $root
try {
    $options = @('--locked')
    if ($Offline) { $options += '--offline' }
    $hostTriple = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    if ($hostTriple -ne 'x86_64-pc-windows-msvc') { throw 'Select the Windows x64 MSVC host toolchain.' }
    cargo build --release -p gitflux @options
    if ($LASTEXITCODE) { throw 'Desktop build failed' }
    $metadata = cargo metadata --format-version 1 --filter-platform $hostTriple @options | ConvertFrom-Json -AsHashtable
    if ($LASTEXITCODE) { throw 'Cargo metadata failed' }
    $desktop = $metadata.packages | Where-Object name -eq 'gitflux'
    $folder = Join-Path $root 'dist\GitFlux'
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    $binary = Join-Path $folder 'GitFlux.exe'
    Copy-Item -LiteralPath (Join-Path $metadata.target_directory 'release\gitflux.exe') -Destination $binary -Force
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'START.md') -Destination $folder -Force
    $noticePath = Join-Path $folder 'THIRD-PARTY.txt'
    $output = [System.IO.StreamWriter]::new($noticePath, $false, [System.Text.UTF8Encoding]::new($false))
    try {
        $output.WriteLine('GitFlux preview | Windows dependency inventory (including build and test dependencies)')
        foreach ($pkg in ($metadata.packages | Where-Object source | Sort-Object name,version)) {
            $output.WriteLine()
            $output.WriteLine("=== $($pkg.name) $($pkg.version) | $($pkg.license) | $($pkg.repository) ===")
            $source = Split-Path -Parent $pkg.manifest_path
            $files = Get-ChildItem -File -LiteralPath $source | Where-Object { $_.Name -match '^(LICENSE|LICENCE|NOTICE|COPYING)([._-]|$)' }
            foreach ($f in $files) {
                $output.WriteLine($f.Name)
                $output.WriteLine([System.IO.File]::ReadAllText($f.FullName))
            }
        }
        & "$PSScriptRoot/runtime-notices.ps1" ($metadata.build_directory ?? $metadata.target_directory) $output
    } finally { $output.Dispose() }
    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $binary).Hash
    $buildInfo = Join-Path $folder 'BUILD.txt'
    @("GitFlux $($desktop.version) preview | $hostTriple | unsigned", (rustc --version), (git --version),
        "GitFlux.exe SHA256 $digest", "Cargo.lock SHA256 $((Get-FileHash -LiteralPath Cargo.lock).Hash)") |
        Set-Content -LiteralPath $buildInfo -Encoding utf8
    $zip = Join-Path $root "dist\GitFlux-$($desktop.version)-preview-win-x64.zip"
    Compress-Archive -LiteralPath @($binary, (Join-Path $folder 'START.md'), $noticePath, $buildInfo) -DestinationPath $zip -Force
    $digest = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    "$digest  $(Split-Path -Leaf $zip)" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
    Write-Output $zip
    Write-Output $digest
} finally { Pop-Location }
