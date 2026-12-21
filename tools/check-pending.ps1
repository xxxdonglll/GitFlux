# Exercise only a disposable repository and a private copy of the packaged application.
param([Parameter(Mandatory)][string]$Executable,[ValidateSet('dark','light')][string]$Theme='dark',[switch]$Large)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
foreach($key in 'GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_COMMON_DIR','GIT_OBJECT_DIRECTORY'){
    if(Test-Path "Env:$key"){throw 'Use a clean shell for the test repository'}
}
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\pending-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$sample=Join-Path $qa 'Aurora'
. "$PSScriptRoot/probe-input.ps1"
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE','GIT_CONFIG_GLOBAL','GIT_CONFIG_NOSYSTEM'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
$listX=362
$treeX=431
function Assert-VisibleCounts([int]$Staged,[int]$Unstaged){
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        $frame=Import-Csv -LiteralPath "$qa/timings-$($p.Id).csv" | Where-Object event -eq 'file_rows_next_frame' | Select-Object -Last 1
        if($frame -and [int]$frame.staged -eq $Staged -and [int]$frame.unstaged -eq $Unstaged){return}
        Start-Sleep -Milliseconds 100
    }while($timer.Elapsed.TotalSeconds -lt 4)
    Save-ProbeWindow 'unexpected-view'
    throw "Expected $Staged staged and $Unstaged unstaged rows"
}
function Assert-ActiveMode([int]$X) {
    $trace="$qa/timings-$($p.Id).csv"
    $before=@((Import-Csv -LiteralPath $trace).event -eq 'file_rows_ready').Count
    Select-ProbeInput $X 113 ''
    if(@((Import-Csv -LiteralPath $trace).event -eq 'file_rows_ready').Count -ne $before){
        throw 'Clicking the active view rebuilt its rows'
    }
}
function Get-IndexPaths {
    $names=git --no-optional-locks -C $sample diff --cached --name-only
    if($LASTEXITCODE){throw 'Cannot check the test index'}
    $names -join ','
}
function Assert-IndexPaths([string]$Paths) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do{
        Start-Sleep -Milliseconds 100
        $result=Get-IndexPaths
        if($result -ceq $Paths){
            # Git can finish writing before the new rows reach the window.
            $expected=if($Paths){$Paths.Split(',').Length}else{0}
            $events=Import-Csv -LiteralPath "$qa/timings-$($p.Id).csv"
            $last=@($events|Where-Object event -eq 'status_loaded')[-1]
            $frame=@($events|Where-Object event -eq 'file_rows_next_frame')[-1]
            if($last -and $frame -and [int]$last.staged -eq $expected -and [double]$frame.from_main_ms -ge [double]$last.from_main_ms){
                Start-Sleep -Milliseconds 250
                return
            }
        }
    }while($timer.Elapsed.TotalSeconds -lt 8)
    Save-ProbeWindow 'unexpected'
    throw "Expected [$Paths], actual [$result]"
}
function Assert-StableRefresh {
    $events=(Import-Csv -LiteralPath "$qa/timings-$($p.Id).csv").event
    $offset=[array]::LastIndexOf($events, 'index_write_started')
    if($offset -lt 0){throw 'No index operation recorded'}
    $refresh=$events[$offset..($events.Length-1)]
    $unexpected=$refresh | Where-Object {$_ -in 'toolbar_cache_replaced','file_rows_cleared','diff_model_cleared'}
    if($unexpected -or 'file_rows_next_frame' -notin $refresh -or 'diff_model_ready' -notin $refresh){
        throw "Unexpected refresh sequence: $refresh"
    }
}
function Assert-Partial {
    $cached=git --no-optional-locks -C $sample diff --cached -U0 -- src/config.rs
    $work=git --no-optional-locks -C $sample diff -U0 -- src/config.rs
    if(!($cached -match '^\+.*BUILD') -or ($cached -match '^\+.*CACHE') -or !($work -match '^\+.*CACHE') -or ($work -match '^\+.*BUILD')){throw 'Partial change mismatch'}
}
try {
    $env:GITFLUX_HOME=$qa
    $env:GITFLUX_TIMINGS='1'
    $env:GITFLUX_DPI_TEST=$null
    $env:GITFLUX_CASE=$null
    $env:GIT_CONFIG_GLOBAL='NUL'
    $env:GIT_CONFIG_NOSYSTEM='1'
    @{theme=$Theme}|ConvertTo-Json|Set-Content -LiteralPath "$qa/settings.json"
    & "$root\target\release\gitflux-bench.exe" sample $sample|Out-Null
    if($LASTEXITCODE){throw 'Sample generation failed'}
    $asset='assets/0000/item_000001.txt'
    $src='src/config.rs'
    $initial=(Get-FileHash -LiteralPath "$sample/$src").Hash
    if($Large){
        $extra=New-Item -ItemType Directory -Path "$sample/zzz"
        for($i=0;$i -lt 2001;$i++){[IO.File]::WriteAllText("$extra/f$i.txt","file")}
    }
    & $exe $sample --files
    Start-Sleep -Seconds 2
    $p=Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Select-Object -First 1
    if(!$p -or 'viewport_1200x800_100pct' -notin (Import-Csv "$qa/timings-$($p.Id).csv").event){throw 'Requires a 1200x800 window at 100% scale'}
    if($Large){
        Assert-VisibleCounts 1 2004
        Save-ProbeWindow 'before'
        Select-ProbeInput 1083 332 ''
        Assert-IndexPaths "$asset,$src"
        Assert-VisibleCounts 2 2004
        Assert-Partial
        Assert-StableRefresh
        Save-ProbeWindow 'after'
        'Verified partial staging over 2,005 changed paths with no intermediate clears'
        return
    }
    Assert-VisibleCounts 1 3
    Save-ProbeWindow 'flat'
    Select-ProbeInput 235 431 ''
    Select-ProbeInput 272 113 ''
    Save-ProbeWindow 'types'
    Select-ProbeInput 328 193 ''
    Assert-VisibleCounts 0 3
    Select-ProbeInput 1030 113 '00000.txt'
    Assert-VisibleCounts 0 2
    Select-ProbeInput $treeX 113 ''
    Assert-VisibleCounts 0 1
    Assert-ActiveMode $treeX
    Save-ProbeWindow 'filtered-tree'
    Select-ProbeInput $listX 113 ''
    Assert-VisibleCounts 0 2
    Assert-ActiveMode $listX
    Save-ProbeWindow 'filtered-list'
    Assert-IndexPaths $asset
    Select-ProbeInput 457 396 ''
    Assert-VisibleCounts 0 1
    Select-ProbeInput 1174 113 ''
    Assert-VisibleCounts 0 2
    Select-ProbeInput 272 113 ''
    Select-ProbeInput 328 135 ''
    Assert-VisibleCounts 1 3
    Select-ProbeInput 335 432 ''
    'Verified direct switches, active mode, type filter, search and retained checks'
    Select-ProbeInput 1083 332 ''
    Save-ProbeWindow 'partial'
    Assert-IndexPaths "$asset,$src"
    Assert-Partial
    Assert-StableRefresh
    Select-ProbeInput 320 216 ''
    Save-ProbeWindow 'index-pane'
    Assert-Partial
    Select-ProbeInput 1142 336 ''
    Assert-IndexPaths $asset
    'Verified partial file in both panes and unstage hunk from upper pane'
    Select-ProbeInput 336 432 ''
    Select-ProbeInput 1083 332 ''
    Assert-IndexPaths "$asset,$src"
    Assert-Partial
    Select-ProbeInput $treeX 113 ''
    Save-ProbeWindow 'tree'
    Assert-Partial
    Select-ProbeInput 650 190 ''
    Save-ProbeWindow 'index-tab'
    Assert-Partial
    Select-ProbeInput 235 359 ''
    Assert-IndexPaths "$asset,$src"
    if(git --no-optional-locks -C $sample diff --name-only -- $src){throw 'Partial folder not completed'}
    Save-ProbeWindow 'completed'
    Select-ProbeInput 235 359 ''
    Assert-IndexPaths $asset
    if((Get-FileHash -LiteralPath "$sample/$src").Hash -ne $initial){throw 'Working copy changed'}
    'Verified partial folder completion and unstaging'
    Select-ProbeInput 259 269 ''
    Save-ProbeWindow 'folded'
    Select-ProbeInput 235 269 ''
    $first='new/resource_00000.txt'
    $second='new/resource_00001.txt'
    Assert-IndexPaths "$asset,$first,$second"
    Save-ProbeWindow 'folded-checked'
    Select-ProbeInput 235 269 ''
    Assert-IndexPaths $asset
    'Verified collapsed children and untracked paths'
    Select-ProbeInput 1049 113 '00000.txt'
    Save-ProbeWindow 'filtered'
    Select-ProbeInput 235 179 ''
    Assert-IndexPaths "$asset,$first"
    Save-ProbeWindow 'filtered-checked'
    Select-ProbeInput 235 179 ''
    Assert-IndexPaths $asset
    'Verified only matching paths changed; hidden index entries preserved'
    Select-ProbeInput 1174 113 ''
    Select-ProbeInput $listX 113 ''
    Save-ProbeWindow 'return'
    # Check, inspect another diff, check via the context menu, then filter.
    Select-ProbeInput 235 431 ''
    Select-ProbeInput 336 493 ''
    Show-ProbeMenu 342 465
    Save-ProbeWindow 'menu'
    Select-ProbeInput 397 480 ''
    Assert-IndexPaths $asset
    Select-ProbeInput 1030 113 '00001.txt'
    Save-ProbeWindow 'pinned'
    Assert-IndexPaths $asset
    # Force a real Git error in our disposable repository. Retry without rechecking.
    $lockPath=Join-Path $sample '.git/index.lock'
    $lock=[IO.File]::Open($lockPath,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
    try {
        Select-ProbeInput 515 396 ''
        Start-Sleep -Milliseconds 450
        Assert-IndexPaths $asset
        Save-ProbeWindow 'failed'
    } finally {
        $lock.Dispose()
        Remove-Item -LiteralPath $lockPath
    }
    Start-Sleep -Milliseconds 500
    # Retry the same checked set after releasing the index lock.
    Select-ProbeInput 515 396 ''
    Assert-IndexPaths "$asset,$first,$src"
    'Verified failed staging preserves checks for retry'
    Save-ProbeWindow 'staged-filtered'
    Select-ProbeInput 1174 113 ''
    Save-ProbeWindow 'staged'
    'Verified preview, checks and filtering do not write; stage applies both pinned paths only'
    Select-ProbeInput 340 249 ''
    Select-ProbeInput 412 154 ''
    Assert-IndexPaths "$asset,$src"
    Select-ProbeInput 340 219 ''
    Select-ProbeInput 412 154 ''
    Assert-IndexPaths $asset
    'Verified upper pane selected unstage'
    # A checked path survives round trips, but staging in the tree consumes it.
    Select-ProbeInput 336 432 ''
    Select-ProbeInput 1165 155 ''
    Assert-IndexPaths $asset
    Select-ProbeInput $treeX 113 ''
    Assert-IndexPaths $asset
    Select-ProbeInput $listX 113 ''
    Save-ProbeWindow 'restored'
    Select-ProbeInput 515 396 ''
    Assert-IndexPaths "$asset,$src"
    Select-ProbeInput 493 154 ''
    Assert-IndexPaths ''
    Select-ProbeInput 340 463 ''
    Send-ProbeMessage 256 32 0x00390001
    Send-ProbeMessage 257 32 0xc0390001
    Start-Sleep -Milliseconds 300
    Assert-IndexPaths ''
    Save-ProbeWindow 'space'
    Select-ProbeInput $treeX 113 ''
    # new/ is still collapsed from the folded-descendants test.
    Select-ProbeInput 235 299 ''
    Assert-IndexPaths $src
    Select-ProbeInput 235 299 ''
    Assert-IndexPaths ''
    Select-ProbeInput $listX 113 ''
    Select-ProbeInput 515 396 ''
    Assert-IndexPaths ''
    'Verified tree writes only on explicit check and clears stale list checks'
    Select-ProbeInput 340 463 ''
    Select-ProbeInput 1083 332 ''
    Assert-IndexPaths $src
    Assert-Partial
    Select-ProbeInput 456 692 'Only the build number'
    Select-ProbeInput 1157 750 ''
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do{
        Start-Sleep -Milliseconds 150
        $subject=git -C $sample log -1 --format=%s
    }while($subject -cne 'Only the build number' -and $timer.Elapsed.TotalSeconds -lt 6)
    if($subject -cne 'Only the build number'){Save-ProbeWindow 'commit-error';throw 'Commit did not finish'}
    $paths=git -C $sample diff-tree --no-commit-id --name-only -r HEAD
    $result=git -C $sample show "HEAD:$src"
    if(($paths -join ',') -cne $src -or !($result -match 'BUILD: u32 = 97') -or !($result -match 'CACHE: bool = true') -or
        (Get-FileHash -LiteralPath "$sample/$src").Hash -ne $initial){throw 'Wrong partial commit contents'}
    Assert-IndexPaths ''
    Save-ProbeWindow 'committed'
    'Verified commit contains only staged hunk; worktree unchanged'
    Select-ProbeInput 410 396 ''
    Assert-IndexPaths ''
    Select-ProbeInput 457 396 ''
    Select-ProbeInput 515 396 ''
    Assert-IndexPaths ''
    Select-ProbeInput 410 396 ''
    Assert-IndexPaths ''
    Save-ProbeWindow 'selected-all'
    Select-ProbeInput 515 396 ''
    Assert-IndexPaths "$asset,$first,$second,$src"
    Save-ProbeWindow 'all'
    $before=git -C $sample rev-parse HEAD
    Select-ProbeInput 1014 113 'config.rs'
    Select-ProbeInput 456 692 'Hidden changes require confirmation'
    Select-ProbeInput 1157 750 ''
    Save-ProbeWindow 'hidden-confirm'
    Send-ProbeMessage 256 27 0x00010001
    Send-ProbeMessage 257 27 0xc0010001
    Start-Sleep -Milliseconds 400
    if((git -C $sample rev-parse HEAD) -cne $before){throw 'Hidden changes committed without confirmation'}
    Select-ProbeInput 1174 113 ''
    Select-ProbeInput 493 154 ''
    Assert-IndexPaths ''
    'Verified select-all, cancel with hidden files and clear-all'
}finally{
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|ForEach-Object {$_.Kill();$_.WaitForExit()}
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
