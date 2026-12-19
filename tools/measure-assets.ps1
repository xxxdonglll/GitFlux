# Synthetic Unity-style import. Creates a private repository and private preferences.
param(
    [ValidateRange(1,10)][int]$Rounds=3,
    [ValidateRange(100,5000)][int]$Pairs=1000,
    [string]$Executable
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
if(!$Executable){$Executable=Join-Path $root 'target\release\gitflux.exe'}
$bench=Join-Path $root 'target\release\gitflux-bench.exe'
$dir=(New-Item -ItemType Directory -Path (Join-Path $root ("target\assets-"+[guid]::NewGuid()))).FullName
$repo=Join-Path $dir 'Unity 资源'
$exe=Join-Path $dir 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
function Get-Milliseconds { return ([DateTime]::UtcNow-[DateTime]::UnixEpoch).TotalMilliseconds }
function Wait-ForFrame([int]$Count,[double]$After) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while($timer.Elapsed.TotalSeconds -lt 20){
        $trace=Get-ChildItem -LiteralPath $dir -Filter 'timings-*.csv' | Select-Object -First 1
        if($trace){
            $frame=Import-Csv -LiteralPath $trace.FullName | Where-Object {
                $_.event -eq 'file_rows_next_frame' -and [double]$_.unix_ms -ge $After -and $_.staged -eq '0' -and [int]$_.unstaged -eq $Count
            } | Select-Object -First 1
            if($frame){return $frame}
        }
        Start-Sleep -Milliseconds 25
    }
    throw "No matching frame with $Count files. Inspect $dir"
}
$priorHome=$env:GITFLUX_HOME
$priorTiming=$env:GITFLUX_TIMINGS
$priorProbe=$env:GITFLUX_UI_PROBE
try {
    $env:GITFLUX_HOME=$dir
    $env:GITFLUX_TIMINGS='1'
    $env:GITFLUX_UI_PROBE='1'
    git init --quiet -b main $repo
    if($LASTEXITCODE){throw 'init failed'}
    git -C $repo -c user.name=QA -c user.email=qa@example.invalid -c core.hooksPath=.git/hooks -c commit.gpgsign=false commit --quiet --allow-empty -m initial
    if($LASTEXITCODE){throw 'initial commit failed'}
    & $exe $repo --files --compact
    Wait-ForFrame 0 0 | Out-Null
    $trace=Get-ChildItem -LiteralPath $dir -Filter 'timings-*.csv' | Select-Object -First 1
    $data=foreach($i in 1..$Rounds){
        Start-Sleep -Milliseconds 250
        $start=Get-Milliseconds
        $assets=(New-Item -ItemType Directory -Path "$repo\Assets\Batch $i").FullName
        $stream=[IO.File]::Create("$assets\000_scene.bundle")
        try {$stream.SetLength(64MB)} finally {$stream.Dispose()}
        foreach($n in 1..$Pairs){
            $path=Join-Path $assets ("mesh_{0:d5}.asset" -f $n)
            [IO.File]::WriteAllText($path,("%YAML 1.1"+[char]10+"name: mesh_$n"+[char]10))
            [IO.File]::WriteAllText("$path.meta",("fileFormatVersion: 2"+[char]10+"guid: "+[guid]::NewGuid().ToString('N')+[char]10))
        }
        $end=Get-Milliseconds
        $count=$i*(2*$Pairs+1)
        $frame=Wait-ForFrame $count $end
        Start-Sleep -Milliseconds 100
        $pulse=@(Import-Csv -LiteralPath $trace.FullName | Where-Object event -eq 'ui_pulse' | ForEach-Object {[double]$_.unix_ms})
        $gaps=for($j=1;$j -lt $pulse.Length;$j++){
            if($pulse[$j] -ge $start -and $pulse[$j-1] -le [double]$frame.unix_ms){$pulse[$j]-$pulse[$j-1]}
        }
        $gaps=@($gaps|Sort-Object)
        if($gaps.Length -lt 3){throw 'Insufficient foreground samples'}
        $native=@(git -C $repo status --porcelain --untracked-files=all)
        if($LASTEXITCODE -or $native.Length -ne $count){throw 'Git result differs'}
        [pscustomobject]@{
            run=$i
            files=$count
            write_ms=[math]::Round($end-$start,2)
            refresh_ms=[math]::Round(([double]$frame.unix_ms-$end),2)
            intervals=$gaps.Length
            pulse_p95_ms=[math]::Round($gaps[[math]::Ceiling(0.95*$gaps.Length)-1],3)
            pulse_max_ms=[math]::Round($gaps[-1],3)
        }
    }
    $data|Export-Csv -LiteralPath "$dir\assets.csv"
    $data|Format-Table
    $check=& $bench check-status $repo 30
    if($LASTEXITCODE -or $check.Length -ne 31){throw 'check-status failed'}
    $check|Set-Content -LiteralPath "$dir\asset-check.csv" -Encoding ascii
    Write-Output $dir
} finally {
    $env:GITFLUX_HOME=$priorHome
    $env:GITFLUX_TIMINGS=$priorTiming
    $env:GITFLUX_UI_PROBE=$priorProbe
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Stop-Process
}
