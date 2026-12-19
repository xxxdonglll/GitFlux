# Isolated test window, native 100% DPI. -Daily creates a local commit only in the fresh fixture.
param([Parameter(Mandatory)][string]$Executable,[switch]$Daily)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\filters-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$sample=Join-Path $qa 'DialogTest'
& "$root\target\release\gitflux-bench.exe" sample $sample|Out-Null
if($LASTEXITCODE){throw 'sample failed'}
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
try{
$env:GITFLUX_HOME=$qa
$env:GITFLUX_TIMINGS='1'
$env:GITFLUX_DPI_TEST=$null
$env:GITFLUX_CASE=$null
if(-not ('FluxTestInput' -as [type])){
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FluxTestInput {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint timeout, out UIntPtr result);
}
'@
}
function Send-ProbeMessage([int]$Message,[int]$Key,[int]$Data) {
    $owner=0
    $result=[UIntPtr]::Zero
    $handle=$p.MainWindowHandle
    [void][FluxTestInput]::GetWindowThreadProcessId($handle,[ref]$owner)
    if($owner -ne $p.Id -or $p.Path -ne $exe -or $p.HasExited){throw 'Wrong test window'}
    if($Message -in 256,257){
        # GPUI dispatches key bindings in the message loop before WndProc.
        if(![FluxTestInput]::PostMessageW($handle,$Message,$Key,$Data)){throw 'Key event failed'}
    }elseif([FluxTestInput]::SendMessageTimeoutW($handle,$Message,$Key,$Data,2,1000,[ref]$result) -eq [IntPtr]::Zero){throw 'Unresponsive window'}
}
function Select-ProbeInput([int]$X,[int]$Y,[string]$Text) {
    $pt=$X+65536*$Y
    Send-ProbeMessage 512 0 $pt
    Send-ProbeMessage 513 1 $pt
    Send-ProbeMessage 514 0 $pt
    Start-Sleep -Milliseconds 140
    foreach($letter in $Text.ToCharArray()){Send-ProbeMessage 258 ([int]$letter) 1}
    Start-Sleep -Milliseconds 250
}
function Show-ProbeMenu([int]$X,[int]$Y) {
    $pt=$X+65536*$Y
    Send-ProbeMessage 512 0 $pt
    Send-ProbeMessage 516 2 $pt
    Send-ProbeMessage 517 0 $pt
    Start-Sleep -Milliseconds 300
}
function Save-ProbeWindow([string]$Name) {
    & "$PSScriptRoot/capture-window.ps1" -ProcessId $p.Id -File "$qa/$Name.png"
}
function Get-ProbeState {
    @(
        git -C $sample for-each-ref '--format=%(refname) %(objectname)'
        git -C $sample status --porcelain=v2 --branch -uall
        git -C $sample ls-files --stage
    ) -join [Environment]::NewLine
}
if($Daily) {
    foreach($key in 'GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_COMMON_DIR','GIT_OBJECT_DIRECTORY'){
        if(Test-Path "Env:$key"){throw "Run from a clean shell without $key"}
    }
    foreach($case in 'ignore','rebase'){
        if($case -eq 'rebase'){
            git -C $sample -c core.hooksPath=no-hooks -c commit.gpgsign=false commit -qam '预览普通变基'
            if($LASTEXITCODE){throw 'Cannot prepare clean fixture'}
        }
        $before=Get-ProbeState
        $env:GITFLUX_HOME=(New-Item -ItemType Directory -Path (Join-Path $qa $case)).FullName
        try{
            & $exe $sample --files
            Start-Sleep -Seconds 2
            $p=Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Select-Object -First 1
            if(!$p){throw "No instance for $case"}
            $trace=Join-Path $env:GITFLUX_HOME "timings-$($p.Id).csv"
            if('viewport_1200x800_100pct' -notin (Import-Csv $trace).event){throw 'Requires 100% scale'}
            if($case -eq 'ignore'){
                Save-ProbeWindow 'branches'
                Select-ProbeInput 55 313 ''
                Save-ProbeWindow 'folded'
                Show-ProbeMenu 345 478
                Save-ProbeWindow 'ignore-options'
                Select-ProbeInput 420 588 ''
                Save-ProbeWindow 'ignore-preview'
            }else{
                Show-ProbeMenu 79 342
                Save-ProbeWindow 'branch-options'
                Select-ProbeInput 165 451 ''
                Start-Sleep -Milliseconds 650
                Save-ProbeWindow 'rebase-preview'
            }
            if($before -cne (Get-ProbeState)){throw "Unexpected change in $case preview"}
        }finally{
            Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Stop-Process
        }
    }
    $env:GITFLUX_HOME=$qa
}
try{
    & $exe $sample
    Start-Sleep -Seconds 2
    $p=Get-Process -Name GitFlux -EA SilentlyContinue|Where-Object Path -eq $exe|Select-Object -First 1
    if(!$p){throw 'No QA instance'}
    $trace=Join-Path $qa "timings-$($p.Id).csv"
    if('viewport_1200x800_100pct' -notin (Import-Csv $trace).event){throw 'Requires 100% scale'}
    Select-ProbeInput 65 252 'feature'
    Select-ProbeInput 942 129 'Lin'
    $before=@((Import-Csv $trace).event -eq 'history_rows_next_frame').Count
    Send-ProbeMessage 256 13 0x001c0001
    Send-ProbeMessage 257 13 0xc01c0001
    Start-Sleep -Milliseconds 850
    & "$PSScriptRoot/capture-window.ps1" -ProcessId $p.Id -File "$qa/filters.png"
    if(@((Import-Csv $trace).event -eq 'history_rows_next_frame').Count -le $before){throw 'Filter did not reload history'}
    $expectedCount=if($Daily){2}else{4}
    if((git -C $sample status --porcelain -uall|Measure-Object).Count -ne $expectedCount){throw 'Unexpected worktree'}
    $qa
}finally{
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Stop-Process
}
}finally{
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
