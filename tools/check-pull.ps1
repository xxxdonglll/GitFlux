# Exercise pull entirely on disk. Only the disposable GitFlux window receives messages.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
foreach($key in 'GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_COMMON_DIR','GIT_OBJECT_DIRECTORY'){
    if(Test-Path "Env:$key"){throw "Run from a clean shell without $key"}
}
. "$PSScriptRoot/probe-input.ps1"
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\pull-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$upstream=Join-Path $qa 'upstream'
$sample=Join-Path $qa 'PullTest'
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE','GIT_CONFIG_GLOBAL','GIT_CONFIG_NOSYSTEM','GIT_ALLOW_PROTOCOL'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
function Add-ProbeCommit($Path,$Name) {
    Set-Content -LiteralPath "$Path/$Name.txt" -Value $Name
    git -C $Path add -- "$Name.txt"
    if($LASTEXITCODE){throw "Cannot stage $Name"}
    git -C $Path -c user.name=GitFlux -c user.email=test@example.invalid commit -qm $Name
    if($LASTEXITCODE){throw "Cannot commit $Name"}
}
function Wait-ProbeEvent($Name,$Count=$round) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 120
        if(@((Import-Csv $trace).event -eq $Name).Count -ge $Count){return}
    }while($timer.Elapsed.TotalSeconds -lt 8)
    Save-ProbeWindow 'timeout'
    throw "Missing $Name in round $round"
}
function Send-ProbeKey([int]$Key) {
    $scan=switch($Key){9{15} 13{28} 27{1} default{throw 'Unknown key'}}
    $code=($scan -shl 16) -bor 1
    Send-ProbeMessage 256 $Key $code
    Send-ProbeMessage 257 $Key ($code -bor 0xc0000000)
    Start-Sleep -Milliseconds 180
}
try{
    $env:GITFLUX_HOME=$qa
    $env:GITFLUX_TIMINGS='1'
    $env:GITFLUX_DPI_TEST=$null
    $env:GITFLUX_CASE=$null
    $env:GIT_CONFIG_GLOBAL='NUL'
    $env:GIT_CONFIG_NOSYSTEM='1'
    $env:GIT_ALLOW_PROTOCOL='file'
    git init -q -b main $upstream
    if($LASTEXITCODE){throw 'Cannot initialize upstream'}
    Add-ProbeCommit $upstream 'base'
    git -C $qa clone -q upstream PullTest
    if($LASTEXITCODE){throw 'Cannot clone fixture'}
    git -C $sample remote set-url origin ../upstream
    git -C $sample config user.name GitFlux
    git -C $sample config user.email test@example.invalid
    Add-ProbeCommit $sample 'local'
    Add-ProbeCommit $upstream 'remote'
    $before=git -C $sample rev-parse HEAD
    $target=git -C $upstream rev-parse HEAD
    & $exe $sample
    Start-Sleep -Seconds 2
    $p=Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Select-Object -First 1
    if(!$p){throw 'Missing test window'}
    $trace=Join-Path $qa "timings-$($p.Id).csv"
    if('viewport_1200x800_100pct' -notin (Import-Csv $trace).event){throw 'Requires 100% scale'}
    foreach($round in 1,2){
        Select-ProbeInput 102 82 ''
        Wait-ProbeEvent 'sync_confirmation_ready'
        Send-ProbeKey 9
        Send-ProbeKey 13
        Wait-ProbeEvent 'pull_diverged'
        Send-ProbeKey 9
        Send-ProbeKey 9
        Save-ProbeWindow 'diverged'
        Send-ProbeKey 13
        Wait-ProbeEvent 'pull_rebase_preview'
        Save-ProbeWindow 'pull-preview'
        if($round -eq 1){
            Send-ProbeKey 13
            Send-ProbeKey 27
            if((git -C $sample rev-parse HEAD) -ne $before -or (git -C $sample for-each-ref refs/gitflux/undo) -or
                (git -C $sample rev-parse origin/main) -ne $target -or (git -C $sample status --porcelain)){
                throw 'Cancel must only retain fetched refs'
            }
            'Verified cancel without rewriting HEAD or creating backups'
        }else{
            Send-ProbeKey 9
            Send-ProbeKey 13
            Wait-ProbeEvent 'pull_integrated' 1
            if((git -C $sample rev-parse HEAD~1) -ne $target -or (git -C $sample rev-parse "refs/gitflux/undo/$before") -ne $before -or
               (git -C $sample show HEAD:local.txt) -ne 'local' -or (git -C $sample status --porcelain)){
                throw 'Rebase or backup mismatch'
            }
            'Verified rebase, backup and clean worktree'
        }
    }
}finally{
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Stop-Process
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
