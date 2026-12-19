# Restore v0.7 preferences, then exercise trusted and untrusted schedules against a local origin.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\options-"+[guid]::NewGuid()))).FullName
$remote=Join-Path $qa '远端 仓库'
$homeBefore=$env:GITFLUX_HOME
$timingBefore=$env:GITFLUX_TIMINGS
function Invoke-LocalGit([string]$Path) {
    & git -C $Path -c user.name=QA -c user.email=qa@example.invalid -c commit.gpgsign=false -c core.hooksPath=.git/hooks @args
    if ($LASTEXITCODE){throw "Fixture operation failed $args"}
}
function Stop-PrivatePreview([string]$Path){
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $Path | Stop-Process
}
function Wait-ForStartup([string]$Event){
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while($timer.Elapsed.TotalSeconds -lt 15){
        $trace=Get-ChildItem -LiteralPath $env:GITFLUX_HOME -Filter 'timings-*.csv'|Select-Object -First 1
        if($trace -and (Import-Csv -LiteralPath $trace.FullName|Where-Object event -eq $Event)){return}
        Start-Sleep -Milliseconds 75
    }
    throw "Timeout $Event in $qa"
}
$instances=@()
try{
    $env:GITFLUX_TIMINGS='1'
    Invoke-LocalGit $qa init -q -b main $remote
    Invoke-LocalGit $remote commit --allow-empty -m first -q
    $old=Invoke-LocalGit $remote rev-parse HEAD
    foreach($mode in 'legacy','denied','allowed'){
        $dir=(New-Item -ItemType Directory -Path (Join-Path $qa $mode)).FullName
        $env:GITFLUX_HOME=$dir
        $repo=Join-Path $dir '测试 仓库'
        $exe=Join-Path $dir 'GitFlux.exe'
        Copy-Item -LiteralPath $Executable -Destination $exe
        Invoke-LocalGit $qa clone -q --no-local $remote $repo
        $path=Invoke-LocalGit $repo rev-parse --show-toplevel
        $url=Invoke-LocalGit $repo remote get-url origin
        $prefs=@{last=$path; bookmarks=@($path);tabs=@($path);git=(Get-Command git.exe).Source}
        if($mode -ne 'legacy'){
            $prefs.projects=@{$path=@{display=@{files=$true;split=$true;size=12};trusted=($mode -eq 'allowed');auto=@{remote='origin';endpoint=$url;minutes=1}}}
        }
        $settings=Join-Path $dir 'settings.json'
        $prefs|ConvertTo-Json -Depth 6|Set-Content -LiteralPath $settings -Encoding utf8
        $instances+=@([pscustomobject]@{exe=$exe;repo=$repo;mode=$mode})
        & $exe
        if($mode -eq 'legacy'){
            Wait-ForStartup 'history_rows_next_frame'
            $saved=Get-Content -LiteralPath $settings -Raw|ConvertFrom-Json
            if($saved.display.size -ne 13 -or $saved.bookmarks[0] -ne $path -or $saved.projects.psobject.Properties.Count -gt 0){throw 'Migration mismatch'}
            Stop-PrivatePreview $exe
            Write-Output 'Verified legacy preferences and preserved bookmarks'
        } else {
            Wait-ForStartup 'file_rows_next_frame'
        }
    }
    Invoke-LocalGit $remote commit --allow-empty -q -m next
    $next=Invoke-LocalGit $remote rev-parse HEAD
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do{
        Start-Sleep -Milliseconds 500
        $tip=Invoke-LocalGit $instances[2].repo rev-parse origin/main
    }while($tip -ne $next -and $timer.Elapsed.TotalSeconds -lt 78)
    foreach($test in $instances[1..2]){
        $expected=if($test.mode -eq 'allowed'){$next}else{$old}
        if(!(Get-Process -Name GitFlux -ErrorAction SilentlyContinue |Where-Object Path -eq $test.exe)){throw 'Preview exited early'}
        if((Invoke-LocalGit $test.repo rev-parse HEAD) -ne $old -or (Invoke-LocalGit $test.repo rev-parse origin/main) -ne $expected){throw "Schedule mismatch $($test.mode)"}
        Write-Output "Verified $($test.mode) schedule, HEAD unchanged"
    }
    Write-Output $qa
} finally {
    $env:GITFLUX_HOME=$homeBefore
    $env:GITFLUX_TIMINGS=$timingBefore
    foreach($test in $instances){Stop-PrivatePreview $test.exe}
}
