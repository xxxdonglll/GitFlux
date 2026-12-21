# pwsh 7 x64, one instance per script, generated fixtures only.
param(
    [Parameter(Mandatory)][string]$Executable,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedSHA256,
    [ValidateRange(1,120)][int]$Rounds=30,
    [string]$PresentMon,
    [ValidateSet('dark','light','system')][string]$Theme,
    [switch]$RepeatViews,
    [ValidateSet('latency','diff','scroll','memory','all')][string]$Test='all'
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\accept-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
if (!$ExpectedSHA256) { $ExpectedSHA256=(Get-FileHash (Join-Path $root 'target\release\gitflux.exe')).Hash }
if ((Get-FileHash $exe).Hash -ne $ExpectedSHA256){throw 'Unexpected build'}
if(![Environment]::Is64BitProcess){throw 'Use 64-bit pwsh'}
if(-not ('FluxMetrics' -as [type])){Add-Type -Path "$PSScriptRoot/window-metrics.cs"}
$fixtures=@{
    daily='d8d8f8e3a6702949aec8b8b777f150e7dd5ebe36'
    large='3dd9a009e02ff78f6f3b3ce34389190c275e12b8'
    million='200d46cc2b5742b35a57ca8a32d7da7d014024b4'
    'million-unindexed'='200d46cc2b5742b35a57ca8a32d7da7d014024b4'
}
foreach($name in $fixtures.Keys){
    $path=Join-Path $root "target\examples\$name"
    if((git -C $path rev-parse HEAD) -ne $fixtures[$name]){throw "Unexpected $name"}
    if($name -like 'million*' -and ((Test-Path "$path\.git\objects\info\commit-graph") -ne ($name -eq 'million'))){throw "Unexpected index $name"}
}
. "$PSScriptRoot/probe-input.ps1"
function Add-MemorySample {
    $totals=[FluxMetrics]::Tree($process.Id)
    $process.Refresh()
    $memory.Add([pscustomobject]@{ms=[math]::Round($timer.Elapsed.TotalMilliseconds,1);processes=$totals[0];private_ws=$totals[1];total_ws=$totals[2];desktop_cpu_ms=$process.TotalProcessorTime.TotalMilliseconds;desktop_threads=$process.Threads.Count})
}
function Measure-ViewSwitches {
    if('viewport_1200x800_100pct' -notin $events.event){throw 'View switching requires 100% DPI'}
    $p=$process
    $switches=foreach($i in 1..$Rounds){
        foreach($page in 'history','files'){
            $marker=if($page -eq 'history'){'history_rows_next_frame'}else{'file_rows_next_frame'}
            $y=if($page -eq 'history'){151}else{117}
            $start=$timer.Elapsed.TotalMilliseconds
            $before=@(Import-Csv $trace).Count
            Invoke-ProbeClick 70 $y
            do{
                Add-MemorySample
                Start-Sleep -Milliseconds 12
                $elapsed=$timer.Elapsed.TotalMilliseconds-$start
                if($elapsed -gt 4000){throw "Missing view or diff on $page, round $i"}
                $new=@(Import-Csv $trace|Select-Object -Skip $before)
            }while($elapsed -lt 200 -or $marker -notin $new.event -or 'diff_next_frame' -notin $new.event)
            [pscustomobject]@{run=$i;page=$page;ms=$memory[-1].ms;private_ws=$memory[-1].private_ws}
        }
    }
    $switches|Export-Csv "$qa/switches.csv"
}
function Invoke-DesktopProbe([string]$Scenario,[int]$Run){
    $sample=switch($Scenario){'diff'{'daily'} 'memory'{'large'} 'scroll'{'million'} default{$Scenario}}
    $env:GITFLUX_CASE=$Scenario
    $env:GITFLUX_HOME=(New-Item -ItemType Directory -Path "$qa/$Scenario-$Run").FullName
    if($Theme){@{theme=$Theme}|ConvertTo-Json|Set-Content -LiteralPath "$env:GITFLUX_HOME/settings.json"}
    $flags=@("$root\target\examples\$sample")
    if($Scenario -in 'diff','large'){$flags+='--files'}
    $finish=switch($Scenario){
        'large'{'file_rows_next_frame'}
        'diff'{'probe_done'}
        'scroll'{'scroll_end'}
        'memory'{'memory_files'}
        default{'history_rows_next_frame'}
    }
    $process=$null
    $pm=$null
    try{
        & $exe @flags
        $timer=[Diagnostics.Stopwatch]::StartNew()
        do{
            $process=Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
            if(!$process){Start-Sleep -Milliseconds 10}
        }while(!$process -and $timer.Elapsed.TotalSeconds -lt 4)
        if(!$process){throw 'Missing process'}
        $birth=($process.StartTime.ToUniversalTime()-[DateTime]::UnixEpoch).TotalMilliseconds
        $trace="$env:GITFLUX_HOME\timings-$($process.Id).csv"
        if($Scenario -eq 'scroll' -and $PresentMon){
            $freq=[Diagnostics.Stopwatch]::Frequency
            $offset=([DateTime]::UtcNow-[DateTime]::UnixEpoch).TotalMilliseconds-[Diagnostics.Stopwatch]::GetTimestamp()*1000.0/$freq
            [pscustomobject]@{unix_minus_qpc_ms=$offset;frequency=$freq;process_id=$process.Id}|Export-Csv "$qa/clock.csv"
            $pm=Start-Process -FilePath $PresentMon -WindowStyle Hidden -PassThru -ArgumentList "--process_id $($process.Id) --session_name Flux$($process.Id) --qpc_time_ms --timed 34 --terminate_after_timed --no_console_stats --output_file ""$qa\present.csv""" -RedirectStandardError "$qa\pm-errors.txt" -RedirectStandardOutput "$qa\pm-log.txt"
        }
        $memory=[Collections.Generic.List[object]]::new()
        $composition=[Collections.Generic.List[string]]::new()
        $composition.Add('unix_ms,foreground,visible_of_9,width,height,hz_num,hz_den,visible,minimized,cloaked,x,y')
        $responded=$null
        $limit=if($Scenario -eq 'scroll'){42}else{15}
        do{
            if($process.HasExited){throw "Exited $Scenario $Run"}
            if($Scenario -eq 'memory'){
                Add-MemorySample
            }
            if(!$responded){
                $process.Refresh()
                if($process.MainWindowHandle -and [FluxMetrics]::Responds($process.MainWindowHandle)){
                    if($Scenario -eq 'scroll'){[FluxMetrics]::ShowProbe($process.MainWindowHandle)}
                    $responded=([DateTime]::UtcNow-[DateTime]::UnixEpoch).TotalMilliseconds-$birth
                }
            }
            if($Scenario -eq 'scroll' -and $responded){
                $composition.Add([FluxMetrics]::Visibility($process.MainWindowHandle))
            }
            if((Test-Path $trace) -and $responded){
                $content=Get-Content -LiteralPath $trace -Raw
                if($content -and $content.Contains("$finish,") -and $content.Contains('status_loaded,') -and $content.Contains('window_next_frame,')){break}
            }
            if($timer.Elapsed.TotalSeconds -gt $limit){throw "Timeout $Scenario $Run"}
            Start-Sleep -Milliseconds $(if($Scenario -eq 'scroll'){500}elseif($Scenario -eq 'memory'){10}else{8})
        }while($true)
        $events=Import-Csv $trace
        if($Scenario -eq 'diff'){
            $start=$null
            $n=0
            $rows=foreach($e in $events){
                switch($e.event){
                    file_selected {if($start){throw 'Overlapping requests'};$start=[double]$e.from_main_ms;$verified=$false}
                    fixture_diff_verified {$verified=$true}
                    diff_next_frame {if($start){
                        if(!$verified){throw 'Unexpected patch'}
                        $n++
                        [pscustomobject]@{run=$n;selection_ms=$start;next_frame_ms=$e.from_main_ms;diff_ms=[math]::Round(([double]$e.from_main_ms-$start),2);added=1000}
                        $start=$null
                    }}
                }
            }
            if($n -ne 30){throw 'Missing selections'}
            $rows|Export-Csv "$qa/diff.csv"
        }elseif($Scenario -eq 'memory'){
            if('memory_history' -notin $events.event){throw 'History not exercised'}
            if($RepeatViews){
                Measure-ViewSwitches
                $idleStart=$timer.Elapsed.TotalSeconds
                do { Add-MemorySample; Start-Sleep -Milliseconds 100 } while ($timer.Elapsed.TotalSeconds-$idleStart -lt 8)
            }
            $memory|Export-Csv "$qa/memory.csv"
            try{
                $c=Get-Counter '\GPU Process Memory(*)\Dedicated Usage','\GPU Process Memory(*)\Shared Usage' -ErrorAction SilentlyContinue
                $gpu=$c.CounterSamples|Where-Object InstanceName -like "pid_$($process.Id)_*"
                if(!$gpu){throw 'No GPU counters'}
                $gpu|Select-Object @{n='counter';e={Split-Path $_.Path -Leaf}},CookedValue|Export-Csv "$qa/gpu.csv"
            }catch{Write-Warning "GPU counter unavailable. $_"}
        }elseif($Scenario -eq 'scroll'){
            $composition|Set-Content -Encoding ascii "$qa/composition.csv"
            $events|Where-Object event -like 'scroll_*'|Export-Csv "$qa/scroll.csv"
            if($pm -and !$pm.WaitForExit(6500)){throw 'ETW timeout'}
        }else{
            $first=($events | Where-Object event -eq $finish)[0]
            $win=($events | Where-Object event -eq 'window_next_frame')[0]
            $status=($events | Where-Object event -eq 'status_loaded')[0]
            if($Scenario -eq 'large' -and ($first.unstaged -ne '10100' -or $first.staged -ne '0')){throw 'Incomplete status'}
            [pscustomobject]@{
                sample=$sample;run=$Run
                interactive_ms=[math]::Round([math]::Max([double]$responded,([double]$win.unix_ms-$birth)),2)
                status_ms=[math]::Round(([double]$status.unix_ms-$birth),2)
                rows_ms=[math]::Round(([double]$first.unix_ms-$birth),2)
                unstaged=$status.unstaged
            }|Export-Csv "$qa/launch.csv" -Append
        }
    }finally{
        if($Scenario -eq 'scroll' -and $composition){ $composition|Set-Content -Encoding ascii "$qa/composition.csv" }
        if($process -and !$process.HasExited -and $process.Path -eq $exe){$process.Kill();$process.WaitForExit()}
    }
}
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
try{
$env:GITFLUX_DPI_TEST=$null
$env:GITFLUX_TIMINGS='1'
if($Test -in 'all','latency'){
    foreach($i in 1..$Rounds){
        foreach($sample in 'daily','large','million','million-unindexed'){Invoke-DesktopProbe $sample $i}
        "Round $i"
    }
}
foreach($case in 'diff','memory','scroll'){
    if($Test -in 'all',$case){Invoke-DesktopProbe $case 1; "Verified $case events"}
}
$qa
}finally{
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
