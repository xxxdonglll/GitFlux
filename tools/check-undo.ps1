# Exercise only a disposable repository and a private copy of the packaged application.
param([Parameter(Mandatory)][string]$Executable,[ValidateSet('dark','light')][string]$Theme='dark')
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
foreach($key in 'GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_COMMON_DIR','GIT_OBJECT_DIRECTORY'){
    if(Test-Path "Env:$key"){throw 'Use a clean shell for the test repository'}
}
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\undo-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$sample=Join-Path $qa 'Example'
. "$PSScriptRoot/probe-input.ps1"
if(-not ('GitFluxUndoFixture' -as [type])){
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GitFluxUndoFixture {
    private delegate bool Enumerate(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] private static extern bool EnumWindows(Enumerate callback, IntPtr data);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr window, System.Text.StringBuilder name, int length);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int w, int h, uint flags);
    public static bool Isolate(int id) {
        bool found = false;
        EnumWindows((window, _) => {
            GetWindowThreadProcessId(window, out int pid);
            if (pid != id) return true;
            var name = new System.Text.StringBuilder(128);
            GetClassName(window, name, name.Capacity);
            if (name.ToString() == "Zed::Window")
                found = SetWindowPos(window, (IntPtr)1, -12000, 40, 0, 0, 0x51);
            return !found;
        }, IntPtr.Zero);
        return found;
    }
}
'@
}
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE','GIT_CONFIG_GLOBAL','GIT_CONFIG_NOSYSTEM'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
function Invoke-TestGit {
    $out = git -C $sample @args
    if ($LASTEXITCODE) { throw "Fixture command failed: git $args" }
    $out
}
function Confirm-UndoDialog([int]$Y=521) {
    Select-ProbeInput 780 $Y ''
}
function Open-UndoDialog([string]$Name,[int]$Y=779) {
    Select-ProbeInput 1062 $Y ''
    Start-Sleep -Milliseconds 420
    Save-ProbeWindow $Name
}
try {
    $env:GITFLUX_HOME=$qa
    $env:GITFLUX_TIMINGS='1'
    $env:GITFLUX_DPI_TEST=$null
    $env:GITFLUX_CASE=$null
    $env:GIT_CONFIG_GLOBAL='NUL'
    $env:GIT_CONFIG_NOSYSTEM='1'
    @{theme=$Theme}|ConvertTo-Json|Set-Content -LiteralPath "$qa/settings.json"
    New-Item -ItemType Directory -Path $sample | Out-Null
    Invoke-TestGit init -q -b main
    Invoke-TestGit config core.hooksPath no-hooks
    Invoke-TestGit config user.name 'GitFlux Test'
    Invoke-TestGit config user.email 'tester@example.invalid'
    Invoke-TestGit config commit.gpgsign false
    Invoke-TestGit config core.autocrlf false
    $ids=@()
    $messages=@('初始化项目', '优化界面布局', "修复登录问题")
    foreach($i in 0..2){
        [IO.File]::WriteAllText("$sample/file-$i.txt","content $i")
        Invoke-TestGit add -- "file-$i.txt"
        Invoke-TestGit commit -q -m $messages[$i]
        $ids+=Invoke-TestGit rev-parse HEAD
    }
    $tree=Invoke-TestGit write-tree
    $p=Start-Process -FilePath $exe -WindowStyle Hidden -ArgumentList @("`"$sample`"","--files") -PassThru
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while(!$p.HasExited -and $timer.Elapsed.TotalSeconds -lt 10){
        if([GitFluxUndoFixture]::Isolate($p.Id)){break}
        Start-Sleep -Milliseconds 50
    }
    $p.Refresh()
    # Keep the private test window away from the user's own workspace and mouse.
    if(!$p.MainWindowHandle -or $p.Path -ne $exe){
        throw 'Could not isolate the test window'
    }
    Start-Sleep -Milliseconds 1550
    if(!$p -or 'viewport_1200x800_100pct' -notin (Import-Csv "$qa/timings-$($p.Id).csv").event){throw 'Requires a 1200x800 window at 100% scale'}
    Save-ProbeWindow 'start'
    Open-UndoDialog 'confirm'
    Select-ProbeInput 705 518 ''
    if((Invoke-TestGit rev-parse HEAD) -ne $ids[2]){throw 'Cancel changed HEAD'}
    'Verified cancel'
    foreach($step in 1..3){
        if($step -eq 3){
            # Click at the default caret, so Alt+click cannot add a second
            # insertion point while the user switches applications.
            Select-ProbeInput 264 727 'draft - '
            Save-ProbeWindow 'manual-draft'
        }
        Open-UndoDialog "confirm-$step"
        Confirm-UndoDialog
        $timer=[Diagnostics.Stopwatch]::StartNew()
        do{
            Start-Sleep -Milliseconds 130
            $latest=Import-Csv "$qa/timings-$($p.Id).csv" | Where-Object event -eq 'status_loaded' | Select-Object -Last 1
        }while([int]$latest.staged -ne $step -and $timer.Elapsed.TotalSeconds -lt 6)
        Start-Sleep -Milliseconds 550
        Save-ProbeWindow "undo-$step"
        if([int]$latest.staged -ne $step){throw "Wrong staged count after step $step"}
        if((Invoke-TestGit write-tree) -ne $tree){throw 'Index was modified'}
        if((Invoke-TestGit symbolic-ref HEAD) -ne 'refs/heads/main'){throw 'Branch changed'}
        if($step -lt 3 -and (Invoke-TestGit rev-parse HEAD) -ne $ids[2-$step]){throw 'Wrong parent'}
        $backup=$ids[3-$step]
        if((Invoke-TestGit rev-parse "refs/gitflux/undo/$backup") -ne $backup){throw 'Backup missing'}
        "Verified undo $step, index, branch and backup"
    }
    if(Invoke-TestGit for-each-ref '--format=%(refname)' refs/heads){throw 'Expected unborn branch'}
    Select-ProbeInput 1062 779 ''
    Save-ProbeWindow 'disabled'
    Select-ProbeInput 1156 780 ''
    Start-Sleep -Milliseconds 900
    Save-ProbeWindow 'recommit'
    if((Invoke-TestGit rev-list --count HEAD) -ne '1' -or (Invoke-TestGit rev-parse 'HEAD^{tree}') -ne $tree){throw 'Root recommit failed'}
    $title=Invoke-TestGit log -1 '--format=%s'
    if($title -cne "draft - $($messages[1])"){throw "Wrong restored draft: $title"}
    'Verified draft restoration, manual edit, disabled button and new root commit'

    # Simulate a fetch arriving after preview, without contacting a server.
    $main=Invoke-TestGit rev-parse HEAD
    Open-UndoDialog 'before-fetch'
    Invoke-TestGit update-ref refs/remotes/origin/main $main
    Confirm-UndoDialog
    Start-Sleep -Milliseconds 950
    Save-ProbeWindow 'blocked'
    if((Invoke-TestGit rev-parse HEAD) -ne $main -or (Invoke-TestGit for-each-ref '--format=%(refname)' "refs/gitflux/undo/$main")){throw 'Published commit was changed'}
    'Verified remote update during confirmation'

    # One merge on top of the known remote tip, with no configured upstream.
    Invoke-TestGit switch -q -c topic
    [IO.File]::WriteAllText("$sample/topic.txt",'from topic')
    Invoke-TestGit add -- topic.txt
    Invoke-TestGit commit -q -m '主题分支改动'
    $topic=Invoke-TestGit rev-parse HEAD
    Invoke-TestGit switch -q main
    Invoke-TestGit merge --no-ff -q -m '合并主题分支' topic
    $merge=Invoke-TestGit rev-parse HEAD
    Send-ProbeMessage 256 116 0x003f0001
    Send-ProbeMessage 257 116 0xc03f0001
    Start-Sleep -Milliseconds 1150
    # The remote warning occupies the 26px status bar.
    Open-UndoDialog 'merge' 753
    Confirm-UndoDialog 532
    Start-Sleep -Milliseconds 1100
    Select-ProbeInput 1062 779 ''
    Save-ProbeWindow 'published'
    if((Invoke-TestGit rev-parse HEAD) -ne $main -or (Invoke-TestGit rev-parse topic) -ne $topic -or
        (Invoke-TestGit rev-parse "refs/gitflux/undo/$merge") -ne $merge -or
        (Invoke-TestGit diff --cached --name-only) -ne 'topic.txt'){throw 'Merge undo failed'}
    'Verified merge undo to first parent, backup and untouched topic'
}finally{
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|ForEach-Object {$_.Kill();$_.WaitForExit()}
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
