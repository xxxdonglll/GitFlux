param([switch]$Offline)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $flags = @('--locked','--release','--workspace')
    if ($Offline) { $flags += '--offline' }
    & "$PSScriptRoot/check-cadence.ps1"
    cargo fmt --all -- --check
    if ($LASTEXITCODE) { throw 'Formatting failed' }
    cargo clippy @flags --all-targets --all-features -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy failed' }
    cargo test @flags --all-features
    if ($LASTEXITCODE) { throw 'Tests failed' }
    cargo build @flags
    if ($LASTEXITCODE) { throw 'Build failed' }
} finally {
    Pop-Location
}
