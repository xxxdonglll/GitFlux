# Simulate an older install and a bad next launch under an ephemeral key.
# The real signing key is never used. Run on a disposable Windows account.
param([switch]$Installed,[string]$Payload='target/payload')
$ErrorActionPreference='Stop'
$root=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$runId=[guid]::NewGuid().ToString("N")
$test=(New-Item -ItemType Directory -Path "$root\target\upgrade-$runId").FullName
$test
$reg="HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GitFlux-QA-$runId"
$credential="GitFlux/Test/Uninstall/$runId"
$seeded=$false
function Set-TestIdentity([string]$Source,[string]$Original,[string]$Replacement) {
    # Change the copied launcher only. Neither a production flag nor GITFLUX_HOME
    # can redirect Credential Manager. Stop if the source layout changes.
    $path=Join-Path $test $Source
    $content=Get-Content -LiteralPath $path -Raw
    if(!$content.Contains($Original)){throw 'Test identity could not be isolated'}
    $content.Replace($Original,$Replacement) | Set-Content -LiteralPath $path -Encoding utf8NoBOM
}
function Test-FixtureCredential {
    # Ignore the header, which echoes the target even when no credential exists.
    $entries=cmdkey.exe "/list:$credential"
    if($LASTEXITCODE){throw 'Could not check the test credential'}
    return [bool]($entries | Where-Object { $_.Trim().EndsWith($credential) })
}
$old=@{}
foreach($key in 'GITFLUX_HOME','APPDATA','LOCALAPPDATA','CARGO_TARGET_DIR'){$old[$key]=[Environment]::GetEnvironmentVariable($key)}
function Invoke-TestBuild {
    cargo build --manifest-path "$test/Cargo.toml" --release --offline --workspace *> "$test/build.log"
    if($LASTEXITCODE){Get-Content "$test/build.log" -Tail 18; throw 'Build failed'}
}
function Invoke-TestPack($source,$out){
    $tempKey | & "$bin/flux-release.exe" $source "$bin/gitflux-bootstrap.exe" "$test/$out" "$PSScriptRoot/update-notes.md"
    if($LASTEXITCODE){throw 'Fixture creation failed'}
}
function Invoke-Transition([string]$RootPath,[string]$Candidate,[bool]$ExpectRollback){
    $manifest=Get-Content "$test/$Candidate/update-win-x64.json" -Raw | ConvertFrom-Json
    $v=$manifest.version
    $expected=if($ExpectRollback){$prior}else{$v}
    Expand-Archive -LiteralPath "$test/$Candidate/GitFlux-$v-win-x64-Portable.zip" -DestinationPath "$test/$Candidate-preview-$script:pass"
    Copy-Item -Recurse -LiteralPath "$test/$Candidate-preview-$script:pass/versions/$v" -Destination "$RootPath/versions"
    $p=Start-Process -FilePath "$RootPath/GitFlux.exe" -WindowStyle Hidden -ArgumentList '--apply',$prior,$v,$manifest.sha256 -PassThru
    if(!$p.WaitForExit(22000) -or $p.ExitCode){throw 'Handoff failed'}
    if((Get-Content "$RootPath/current" -Raw) -ne $expected){throw 'Unexpected active version'}
    if(Test-Path "$RootPath/.gitflux-pending"){throw 'Unfinished journal'}
    $blocked=(Get-Content "$RootPath/.gitflux-failed" -Raw) -eq $manifest.sha256
    if($blocked -ne $ExpectRollback){throw 'Wrong quarantine digest'}
    $exe=[IO.Path]::GetFullPath("$RootPath/versions/$expected/GitFlux.exe")
    for($i=0;$i -lt 80;$i++){
        $ui=Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
        if($ui -and $ui.MainWindowTitle -like '* - GitFlux'){break}
        Start-Sleep -Milliseconds 100
    }
    if(!$ui -or !$ui.MainWindowHandle){throw 'Expected version did not launch'}
    Start-Sleep -Milliseconds 550
    $ui.Refresh()
    if(!$ui.CloseMainWindow() -or !$ui.WaitForExit(5000)){throw 'Could not close test window'}
    "Verified $Candidate (restarted $expected)"
}
Push-Location $root
try {
    $toml=Get-Content Cargo.toml -Raw
    $version=[regex]::Match($toml,'(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
    $prior='0.0.1'
    $toml=$toml.Replace('members = ["apps/*", "crates/*", "features/*", "tools/bench"]','members = ["apps/bootstrap", "crates/*"]').Replace('default-members = ["apps/desktop"]','default-members = ["apps/bootstrap"]')
    foreach($dir in 'crates/update-core','crates/update-windows','crates/platform','crates/ai-core','crates/i18n','apps/bootstrap','apps/desktop/assets'){
        $dst=Join-Path $test $dir
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dst)|Out-Null
        Copy-Item -Recurse -LiteralPath $dir -Destination $dst
    }
    Copy-Item Cargo.lock $test
    Set-TestIdentity 'crates/update-windows/src/setup.rs' '\Uninstall\GitFlux' "\Uninstall\GitFlux-QA-$runId"
    Set-TestIdentity 'crates/platform/src/credentials.rs' 'GitFlux/DeepSeek/default' $credential
    Set-TestIdentity 'crates/update-windows/src/setup/profile.rs' 'GitFlux-user-profile.lock' "GitFlux-QA-$runId.lock"
    $env:CARGO_TARGET_DIR="$root\target\upgrade-build"
    $bin="$env:CARGO_TARGET_DIR\release"
    $tempKey=& target/release/flux-release.exe init
    $pub=$tempKey | & target/release/flux-release.exe public
    if(!$pub -or $pub -eq (Get-Content crates/update-core/public.hex -Raw).Trim()){throw 'Test key setup failed'}
    Set-Content "$test/crates/update-core/public.hex" $pub -Encoding ascii
    Set-Content "$test/Cargo.toml" $toml.Replace("version = ""$version""","version = ""$prior""")
    Invoke-TestBuild
    Invoke-TestPack $Payload prior
    Set-Content "$test/Cargo.toml" $toml
    Invoke-TestBuild
    Invoke-TestPack $Payload success
    if ($Installed) {
        # Exercise the same versioned cleanup entry under the throwaway receipt
        # key and uninstall registration. Keep the production UI out of this test.
        $entry = @'
fn main() {
    let arg = std::env::args().nth(1);
    if arg.as_deref() == Some("--qa-upgrade") {
        let instance = update_windows::instance().unwrap().unwrap();
        update_windows::setup::ensure_cleanup_entry(&instance.install).unwrap();
        return;
    }
    if arg.as_deref() == Some("--uninstall-current") {
        update_windows::setup::uninstall_current().unwrap();
        return;
    }
'@
        Set-TestIdentity 'apps/bootstrap/src/main.rs' 'fn main() {' $entry
        Invoke-TestBuild
        Copy-Item -Recurse $Payload "$test/cleanup"
        Copy-Item "$bin/gitflux-bootstrap.exe" "$test/cleanup/GitFlux.exe" -Force
        Invoke-TestPack "$test/cleanup" legacy
    }
    Copy-Item -Recurse $Payload "$test/bad"
    # Signed executable which exits without a ready signal.
    Set-Content "$test/failure.rs" '#![windows_subsystem="windows"] fn main() { std::process::exit(18) }'
    rustc "$test/failure.rs" -o "$test/bad/GitFlux.exe"
    if($LASTEXITCODE){throw 'Fault fixture build failed'}
    Set-Content "$test/Cargo.toml" $toml.Replace("version = ""$version""",'version = "0.0.2"')
    Invoke-TestBuild
    Invoke-TestPack "$test/bad" failure
    $env:APPDATA="$test\Roaming";$env:LOCALAPPDATA="$test\Local";$env:GITFLUX_HOME="$test\Profile"
    New-Item -ItemType Directory -Path $env:GITFLUX_HOME | Out-Null
    $script:pass=0
    foreach($setup in @($false,$true)){
        if($setup -and !$Installed){continue}
        $script:pass++
        if($setup){
            $dest="$test\自定义 安装位置\GitFlux"
            $p=Start-Process -FilePath "$test/prior/GitFlux-$prior-win-x64-Setup.exe" -WindowStyle Hidden -ArgumentList '--silent','--install-dir',('"' + $dest + '"') -PassThru -Wait
            if($p.ExitCode){throw 'Install failed'}
            if((Get-ItemProperty $reg).InstallLocation -ne $dest){throw 'Wrong installation directory'}
        }else{
            $dest="$test\便携 测试"
            Expand-Archive "$test/prior/GitFlux-$prior-win-x64-Portable.zip" $dest
        }
        Invoke-Transition $dest failure $true
        Invoke-Transition $dest success $false
        if($setup){
            if((Get-ItemProperty -LiteralPath $reg).DisplayVersion -ne $version){throw 'Display version mismatch'}
            $profileFile=Join-Path $env:GITFLUX_HOME 'settings.json'
            Set-Content -LiteralPath $profileFile -Value '{"theme":"light"}' -Encoding utf8NoBOM
            $original=(Get-FileHash -LiteralPath $profileFile).Hash
            $vault = Join-Path $env:GITFLUX_HOME 'chatgpt.dpapi'
            Set-Content -LiteralPath $vault -Value 'synthetic only'
            cmdkey.exe "/generic:$credential" /user:GitFluxQA /pass:synthetic-only | Out-Null
            if($LASTEXITCODE){throw 'Test credential unavailable'}
            $seeded=$true
            if(!(Test-FixtureCredential)){throw 'Test credential not found'}
            $p=Start-Process -FilePath "$dest/GitFlux.exe" -WindowStyle Hidden -ArgumentList '--uninstall','--silent' -PassThru -Wait
            if($p.ExitCode -or (Test-Path -LiteralPath $reg)){throw 'Uninstall failed'}
            if((Get-FileHash -LiteralPath $profileFile).Hash -ne $original -or !(Test-FixtureCredential)){throw 'Silent uninstall lost user data'}
            if(!(Test-Path -LiteralPath $vault)){throw 'Silent uninstall lost the subscription'}
            $dest="$test\purge\GitFlux"
            $p=Start-Process -FilePath "$test/success/GitFlux-$version-win-x64-Setup.exe" -WindowStyle Hidden -ArgumentList '--silent','--install-dir',('"' + $dest + '"') -PassThru -Wait
            if($p.ExitCode -or (Get-ItemProperty $reg).InstallLocation -ne $dest){throw 'Reinstall failed'}
            Set-Content -LiteralPath "$env:GITFLUX_HOME\keep.txt" -Value 'keep'
            $p=Start-Process -FilePath "$dest/GitFlux.exe" -WindowStyle Hidden -ArgumentList '--uninstall','--silent','--purge-user-data' -PassThru -Wait
            if($p.ExitCode -or (Test-Path $reg) -or (Test-Path $profileFile) -or (Test-FixtureCredential)){throw 'Silent cleanup failed'}
            if((Get-Content "$env:GITFLUX_HOME\keep.txt") -ne 'keep'){throw 'Unrelated file removed'}
            if(Test-Path -LiteralPath $vault){throw 'Subscription not removed'}
            $seeded=$false
            'Verified preservation and explicit purge with isolated Windows credentials'
            $dest="$test\legacy-install\GitFlux"
            $p=Start-Process -FilePath "$test/legacy/GitFlux-$version-win-x64-Setup.exe" -WindowStyle Hidden -ArgumentList '--silent','--install-dir',('"' + $dest + '"') -PassThru -Wait
            if($p.ExitCode -or (Get-ItemProperty $reg).InstallLocation -ne $dest){throw 'Legacy fixture installation failed'}
            Remove-ItemProperty -LiteralPath $reg -Name SubscriptionCleanup
            $image="$dest\versions\$version\GitFlux.exe"
            $p=Start-Process -FilePath $image -WindowStyle Hidden -ArgumentList '--qa-upgrade' -PassThru -Wait
            $command=(Get-ItemProperty -LiteralPath $reg).QuietUninstallString
            if($p.ExitCode -or $command -ne ('"' + $image + '" --uninstall-current --silent')){throw 'Legacy cleanup registration failed'}
            Set-Content -LiteralPath $vault -Value 'synthetic only'
            $p=Start-Process -FilePath $image -WindowStyle Hidden -ArgumentList '--uninstall-current','--silent','--purge-user-data' -PassThru -Wait
            if($p.ExitCode -or (Test-Path $reg) -or (Test-Path $vault) -or (Test-Path $image) -or (Test-Path "$dest/GitFlux.exe")){throw 'Versioned uninstall failed'}
            'Verified legacy uninstall registration and cleanup after upgrade'
        }
    }
} finally {
    if($seeded){cmdkey.exe "/delete:$credential" | Out-Null}
    $tempKey=$null
    foreach($key in $old.Keys){[Environment]::SetEnvironmentVariable($key,$old[$key])}
    Pop-Location
}
