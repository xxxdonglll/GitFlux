# Assemble the exact payload before the isolated signing step.
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Push-Location $root
try {
    if (-not $SkipBuild) {
        cargo build --locked --release -p gitflux -p gitflux-bootstrap -p update-core
        if ($LASTEXITCODE) { throw 'Release build failed' }
    }
    if ((rustc -vV | Select-String '^host: ').Line -ne 'host: x86_64-pc-windows-msvc') { throw 'Expected Windows x64 MSVC' }
    $metadata = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json -AsHashtable
    if ($LASTEXITCODE) { throw 'Metadata failed' }
    $version = ($metadata.packages | Where-Object name -eq 'gitflux').version
    if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {throw 'Tag mismatch'}
    $folder = (New-Item -ItemType Directory -Force -Path target/payload).FullName
    Copy-Item -LiteralPath "$($metadata.target_directory)/release/gitflux.exe" -Destination "$folder/GitFlux.exe" -Force
    Copy-Item -LiteralPath LICENSE,"$PSScriptRoot/START.md" -Destination $folder -Force
    $packages = $metadata.packages | Where-Object source | Sort-Object name,version
    $apache = Join-Path (Split-Path -Parent ($packages | Where-Object name -eq 'anyhow').manifest_path) 'LICENSE-APACHE'
    $mit = [IO.File]::ReadAllText("$root/LICENSE")
    $i18n = Join-Path (Split-Path -Parent ($packages | Where-Object name -eq 'rust-i18n').manifest_path) 'LICENSE'
    $output = [IO.StreamWriter]::new("$folder/THIRD-PARTY.txt",$false,[Text.UTF8Encoding]::new($false))
    try {
        $output.WriteLine('GitFlux | Windows dependency notices, including build and test tools')
        $output.WriteLine('Unmodified crate sources (including MPL-2.0 components) are available at the individual URLs below.')
        foreach ($pkg in $packages) {
            $output.WriteLine("=== $($pkg.name) $($pkg.version) | $($pkg.license) | $($pkg.repository) ===")
            $output.WriteLine("Source: https://crates.io/api/v1/crates/$($pkg.name)/$($pkg.version)/download")
            $dir = Split-Path -Parent $pkg.manifest_path
            $files = @(Get-ChildItem -File -LiteralPath $dir | Where-Object Name -match '^(LICENSE|LICENCE|NOTICE|COPYING)([._-]|$)')
            if (!$files.Count) {
                if ($pkg.license -match 'Apache-2.0') { $output.WriteLine([IO.File]::ReadAllText($apache)) }
                elseif ($pkg.name -like 'rust-i18n-*') { $output.WriteLine([IO.File]::ReadAllText($i18n)) }
                elseif ($pkg.name -eq 'taffy') { $output.WriteLine([IO.File]::ReadAllText("$PSScriptRoot/taffy.LICENSE")) }
                elseif ($pkg.license -eq 'MIT' -and $pkg.authors) {
                    $output.WriteLine($mit.Replace('2026 xxxdonglll and GitFlux contributors',($pkg.authors -join ', ')))
                } else { throw "Review missing license for $($pkg.name)" }
            }
            foreach ($file in $files) { $output.WriteLine([IO.File]::ReadAllText($file.FullName)) }
        }
        & "$PSScriptRoot/runtime-notices.ps1" ($metadata.build_directory ?? $metadata.target_directory) $output
    } finally { $output.Dispose() }
    @("GitFlux $version | windows-x64 | Authenticode: unsigned | updates: Ed25519", (rustc -V), (git --version),
        "Commit $(git rev-parse HEAD)", "Lockfile SHA-256 $((Get-FileHash Cargo.lock).Hash)",
        "GitFlux.exe SHA-256 $((Get-FileHash "$folder/GitFlux.exe").Hash)") |
        Set-Content -LiteralPath "$folder/BUILD.txt" -Encoding utf8
} finally { Pop-Location }
