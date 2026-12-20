# Exercise the shipping assets in a fresh profile on a disposable Windows runner.
param([Parameter(Mandatory)][string]$Assets,[switch]$Launch)
$ErrorActionPreference='Stop'
$reg='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GitFlux'
if(Test-Path -LiteralPath $reg){throw 'Use a user without an existing GitFlux installation.'}
$dir=(Resolve-Path -LiteralPath $Assets).Path
$v=(Get-Content -LiteralPath "$dir/update-win-x64.json" -Raw | ConvertFrom-Json).version
if($v -notmatch '^\d+\.\d+\.\d+$'){throw 'Invalid version'}
$base="GitFlux-$v-win-x64"
# Use the same workspace volume and ordinary directory tree as rehearse.ps1.
# A runner's redirected user TEMP may include junctions rejected by setup.
$work=Join-Path $PSScriptRoot '..\..\target'
$test=(New-Item -ItemType Directory -Path (Join-Path $work ("GitFlux 测试 "+[guid]::NewGuid()))).FullName
$test
$old=@{}
foreach($key in 'APPDATA','LOCALAPPDATA','GITFLUX_HOME'){ $old[$key]=[Environment]::GetEnvironmentVariable($key) }
function Invoke-SetupTest([string]$Program,[string[]]$Arguments){
    $p=Start-Process -FilePath $Program -ArgumentList $Arguments -WindowStyle Hidden -Wait -PassThru
    if($p.ExitCode){throw "Setup test failed ($($p.ExitCode)) for $Program $Arguments"}
}
function Confirm-Window([string]$Path){
    if(!$Launch){return}
    $start=Join-Path $Path 'GitFlux.exe'
    $p=Start-Process -FilePath $start -WindowStyle Hidden -PassThru
    if(!$p.WaitForExit(8000) -or $p.ExitCode){throw 'Bootstrap error'}
    $exe=Join-Path $Path "versions\$v\GitFlux.exe"
    for($n=0;$n -lt 100;$n++){
        $ui=Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
        if($ui -and $ui.MainWindowHandle -and $ui.MainWindowTitle -like '* - GitFlux'){break}
        Start-Sleep -Milliseconds 100
    }
    if(!$ui -or !$ui.MainWindowHandle -or $ui.MainWindowTitle -notlike '* - GitFlux'){throw 'No window'}
    Start-Sleep -Milliseconds 550
    $ui.Refresh()
    if(!$ui.CloseMainWindow() -or !$ui.WaitForExit(5000)){throw 'Failed to close test instance'}
}
try {
    $env:APPDATA="$test\Roaming";$env:LOCALAPPDATA="$test\Local";$env:GITFLUX_HOME="$test\Profile"
    $app="$test\Local\Programs\GitFlux"
    $link="$test\Roaming\Microsoft\Windows\Start Menu\Programs\GitFlux.lnk"
    $zip="$test\便携 版"
    New-Item -ItemType Directory -Path $env:GITFLUX_HOME | Out-Null
    Set-Content -LiteralPath "$env:GITFLUX_HOME/settings.json" -Value '{"theme":"light","tabs":[]}' -NoNewline
    $original=(Get-FileHash -LiteralPath "$env:GITFLUX_HOME/settings.json").Hash
    Expand-Archive -LiteralPath "$dir/$base-Portable.zip" -DestinationPath $zip
    Invoke-SetupTest "$dir/$base-Setup.exe" @('--silent')
    if(!(Test-Path -LiteralPath $link) -or (Get-ItemProperty -LiteralPath $reg).DisplayVersion -ne $v){throw 'Missing shortcut or uninstall record'}
    foreach($path in $app,$zip) {
        if((Get-Content -LiteralPath "$path/current" -Raw) -ne $v){throw 'Invalid current pointer'}
        if((Get-FileHash -LiteralPath "$path/versions/$v/GitFlux.exe").Hash -ne (Get-FileHash "$zip/versions/$v/GitFlux.exe").Hash){throw 'Payload mismatch'}
        Confirm-Window $path
    }
    Set-Content -LiteralPath "$app/user-file.txt" -Value 'keep'
    # A valid same-version directory used to skip the incoming files entirely.
    $guide="$app/versions/$v/START.md"
    Set-Content -LiteralPath $guide -Value 'outdated test copy'
    Invoke-SetupTest "$dir/$base-Setup.exe" @('--silent')
    if((Get-FileHash $guide).Hash -ne (Get-FileHash "$zip/versions/$v/START.md").Hash){throw 'Reinstall did not refresh the payload'}
    Invoke-SetupTest "$dir/$base-Setup.exe" @('--silent')
    if(!(Test-Path -LiteralPath $link)){throw 'Reinstall lost shortcut'}
    Invoke-SetupTest "$app/GitFlux.exe" @('--uninstall','--silent')
    if((Test-Path -LiteralPath $link) -or (Test-Path -LiteralPath $reg) -or (Test-Path -LiteralPath "$app/GitFlux.exe")){throw 'Uninstall incomplete'}
    if(!(Test-Path -LiteralPath "$app/user-file.txt") -or (Get-FileHash "$env:GITFLUX_HOME/settings.json").Hash -ne $original){throw 'Data loss'}
    'Verified install, shortcut, portable parity, registry, uninstall and retained user data.'
} finally {
    foreach($key in $old.Keys){[Environment]::SetEnvironmentVariable($key,$old[$key])}
}
