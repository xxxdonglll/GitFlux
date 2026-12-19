# PresentMon CLI, CPUStartQPCTime in milliseconds (--qpc_time_ms).
param([Parameter(Mandatory)][string]$Directory,[int]$Hz=165)
$ErrorActionPreference='Stop'
$events=Import-Csv "$Directory/scroll.csv"
$start=[double]$events[0].unix_ms
$clock=Import-Csv "$Directory/clock.csv"
$offset=[double]$clock.unix_minus_qpc_ms
$duration=[double]$events[-1].unix_ms-$start
if($events[0].event -ne 'scroll_start' -or $events[-1].event -ne 'scroll_end' -or $duration -lt 29999){throw 'Incomplete scroll'}
$frames=Import-Csv "$Directory/present.csv"
if(!$frames[0].CPUStartQPCTime -or ($frames.ProcessID|Sort-Object -Unique).Count -ne 1){throw 'Expected one process and QPC timestamps'}
if(($frames.SwapChainAddress | Sort-Object -Unique).Count -ne 1 -or ($clock.process_id -and $clock.process_id -ne $frames[0].ProcessID)){throw 'Unexpected swap chain or PID'}
$submitted=[Collections.Generic.List[object]]::new()
$presented=0
$rows=foreach($f in $frames){
    $begin=[double]$f.CPUStartQPCTime+$offset-$start
    if($begin -ge 0 -and $begin -lt 30000){$submitted.Add($f);$presented++}
    if($f.DisplayLatency -ne 'NA' -and $f.DisplayedTime -ne 'NA' -and [double]$f.DisplayedTime -gt 0){
        $display=$begin+[double]$f.DisplayLatency
        if($display -ge 0 -and $display -lt 30000){
            [pscustomobject]@{
                display_ms=[math]::Round($display,3)
                duration_ms=$f.DisplayedTime
                latency_ms=$f.DisplayLatency
                sync=$f.SyncInterval
            }
        }
    }
}
if(!$rows){throw 'No matching displayed frames'}
$rows|Export-Csv "$Directory/display.csv"
# Latency distributions describe frames submitted in the window. Display
# counts instead use display timestamps, so boundary counts may differ.
$stats=foreach($metric in 'FrameTime','CPUBusy','GPUTime','GPULatency','GPUBusy','DisplayLatency','DisplayedTime'){
    $values=[Collections.Generic.List[double]]::new()
    foreach($f in $submitted){
        if($f.$metric -and $f.$metric -ne 'NA'){$values.Add([double]$f.$metric)}
    }
    $values.Sort()
    $n=$values.Count
    if($n -gt 0){
        [PSCustomObject]@{metric=$metric;n=$n;p50=$values[[math]::Ceiling($n*0.50)-1];p95=$values[[math]::Ceiling($n*0.95)-1];p99=$values[[math]::Ceiling($n*0.99)-1]}
    }
}
$stats|Export-Csv "$Directory/latency.csv"
$probes=@()
if(Test-Path "$Directory/composition.csv"){
    $probes=@(Import-Csv "$Directory/composition.csv" | Where-Object {[double]$_.unix_ms -ge $start -and [double]$_.unix_ms -lt $start+30000})
}
$last=$start
$maxGap=0.0
$inView=$focus=$minimized=$correctRate=0
foreach($p in $probes){
    $maxGap=[math]::Max($maxGap,[double]$p.unix_ms-$last)
    $last=[double]$p.unix_ms
    if($p.visible_of_9 -eq 9 -and $p.visible -eq 1 -and $p.minimized -eq 0 -and $p.cloaked -eq 0 -and [int]$p.width -gt 0 -and [int]$p.height -gt 0){$inView++}
    if($p.foreground -eq 1){$focus++}
    if($p.minimized -eq 1){$minimized++}
    if([double]$p.hz_den -gt 0 -and [math]::Abs([double]$p.hz_num/[double]$p.hz_den-$Hz) -lt 0.5){$correctRate++}
}
$maxGap=[math]::Max($maxGap,$start+30000-$last)
$covered=([double]$frames[0].CPUStartQPCTime+$offset -le $start+50 -and [double]$frames[-1].CPUStartQPCTime+$offset -ge $start+29950)
$motion=$true
if($events[0].PSObject.Properties.Name -contains 'scroll_y'){
    # With the 1,050 px/s, 2,400 px triangular trajectory, every five
    # seconds must include a full excursion. Keep all failed runs visible.
    $ranges=0..5|ForEach-Object {[pscustomobject]@{lo=2400.0;hi=0.0}}
    foreach($e in $events){
        $t=[double]$e.from_main_ms-[double]$events[0].from_main_ms
        if($e.event -ne 'scroll_frame' -or $t -lt 0 -or $t -ge 30000){continue}
        $r=$ranges[[math]::Floor($t/5000)]
        $r.lo=[math]::Min($r.lo,[double]$e.scroll_y)
        $r.hi=[math]::Max($r.hi,[double]$e.scroll_y)
    }
    foreach($r in $ranges){if($r.hi-$r.lo -lt 2200){$motion=$false}}
}else{$motion=$false}
$valid=$motion -and $covered -and $maxGap -le 1000 -and $inView -eq $probes.Count -and $correctRate -eq $probes.Count
$threshold=[math]::Ceiling(0.95*30*$Hz)
[pscustomobject]@{
    seconds=30
    hz=$Hz
    callbacks=$events.Count-2
    captured=$frames.Count
    presented=$presented
    samples=$probes.Count
    unobstructed=$inView
    foreground=$focus
    minimized=$minimized
    hz_matches=$correctRate
    max_gap_ms=[math]::Round($maxGap,1)
    trace_covered=$covered
    motion_verified=$motion
    eligible=$valid
    required=$threshold
    pass=($valid -and $rows.Count -ge $threshold)
    displayed=$rows.Count
    cycles=30*$Hz
    percent=[Math]::Round(100*$rows.Count/(30*$Hz),2)
}|Tee-Object -Variable summary
$summary|Export-Csv "$Directory/frames.csv"
