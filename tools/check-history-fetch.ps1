# HIST-001. Isolated working trees, one publication before and one after startup.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\fetch-"+[guid]::NewGuid()))).FullName
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
if ((Get-FileHash $exe).Hash -ne (Get-FileHash (Join-Path $root 'target\release\gitflux.exe')).Hash){throw 'Unexpected build'}
$oldHome=$env:GITFLUX_HOME
$oldTiming=$env:GITFLUX_TIMINGS
$oldConfig=$env:GIT_CONFIG_GLOBAL
$oldSystem=$env:GIT_CONFIG_NOSYSTEM
$source=Join-Path $qa 'source'
$local=Join-Path $qa 'local'
function Wait-GitFluxFrame([string]$Event) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 15) {
        if($child.HasExited){throw 'Preview closed early'}
        $trace=Join-Path $qa "timings-$($child.Id).csv"
        if((Test-Path -LiteralPath $trace) -and (Import-Csv -LiteralPath $trace | Where-Object event -eq $Event)){return}
        Start-Sleep -Milliseconds 40
    }
    throw "Missing $Event in $qa"
}
try{
    $env:GITFLUX_HOME=$qa
    $env:GITFLUX_TIMINGS='1'
    $env:GIT_CONFIG_GLOBAL=Join-Path $qa 'empty.gitconfig'
    $env:GIT_CONFIG_NOSYSTEM='1'
    git init -q -b main $source
    git -C $source config user.name GitFlux
    git -C $source config user.email test@example.invalid
    foreach ($n in 1..36){
        [IO.File]::WriteAllText("$source/sample.txt","sample $n")
        git -C $source add sample.txt
        git -C $source commit -q -m "sample $n"
    }
    git clone -q --no-hardlinks -- $source $local
    $selected=git -C $local rev-parse HEAD
    # GPUI's frame callback requires a drawable window.
    & $exe $local --compact
    $child=Get-Process -Name GitFlux | Where-Object Path -eq $exe | Select-Object -First 1
    if(!$child){throw 'Preview failed to start'}
    Wait-GitFluxFrame 'diff_model_ready'
    foreach($n in 37..41){
        [IO.File]::WriteAllText("$source/sample.txt","new $n")
        git -C $source commit -q -am "new $n"
    }
    git -C $local fetch -q --no-tags origin
    Wait-GitFluxFrame 'history_position_kept'
    if((git -C $local rev-parse HEAD) -ne $selected -or (git -C $local rev-parse refs/remotes/origin/main) -ne (git -C $source rev-parse HEAD)){throw 'Unexpected reference'}
    Copy-Item -LiteralPath "$qa/timings-$($child.Id).csv" -Destination "$qa/fetch.csv"
    Write-Output $qa
}finally{
    if($child -and !$child.HasExited){$child | Stop-Process}
    $env:GITFLUX_HOME=$oldHome
    $env:GITFLUX_TIMINGS=$oldTiming
    $env:GIT_CONFIG_GLOBAL=$oldConfig
    $env:GIT_CONFIG_NOSYSTEM=$oldSystem
}
