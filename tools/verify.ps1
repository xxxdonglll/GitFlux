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
    # Hosted Windows runners can exercise real links even when a local
    # developer account only has permission to test the denial path.
    if ($IsWindows -and $env:GITHUB_ACTIONS -eq 'true') {
        cargo test @flags --all-features --test sync ai_pull::rehearsal::special::real_link_round_trip_including_dangling_and_external_targets -- --ignored --exact
        if ($LASTEXITCODE) { throw 'Symbolic link round trip failed' }
    }
    cargo build @flags
    if ($LASTEXITCODE) { throw 'Build failed' }
} finally {
    Pop-Location
}
