# Run in a dedicated pwsh process. This script creates a disposable fixture and home.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\layout-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$sample=Join-Path $qa 'DialogTest'
& "$root\target\release\gitflux-bench.exe" sample $sample | Out-Null
if($LASTEXITCODE){throw 'sample failed'}
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
try{
$env:GITFLUX_TIMINGS='1'
foreach($case in 'files','history','select-file','search','options','display','tools','sync-options','compact','home'){
    $env:GITFLUX_HOME=(New-Item -ItemType Directory -Path (Join-Path $qa $case)).FullName
    $env:GITFLUX_CASE=$case
    $scale=$case -in 'files','history'
    $env:GITFLUX_DPI_TEST=if($scale){'1'}else{$null}
    $flags=@()
    if($case -ne 'home'){$flags+=$sample}
    if($case -in 'files','select-file','compact'){$flags+='--files'}
    if($case -eq 'compact'){$flags+='--compact'}
    try{
        & $exe @flags
        $timer=[Diagnostics.Stopwatch]::StartNew()
        $steps=if($scale){'100','125','150','175','200','100'}else{'native'}
        $i=0
        foreach($step in $steps){
            $ready=$false
            do{
                Start-Sleep -Milliseconds 60
                $p=Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
                if(!$p -or !$p.MainWindowHandle){continue}
                $trace=Join-Path $env:GITFLUX_HOME "timings-$($p.Id).csv"
                $events=(Import-Csv $trace).event
                if($scale){
                    $ready=@($events -like 'dpi_*').Count -gt $i
                }else{
                    $event=if($case -eq 'home'){'window_next_frame'}else{'status_loaded'}
                    $ready=($event -in $events) -and ($timer.Elapsed.TotalSeconds -gt 1.4)
                }
            }while(!$ready -and $timer.Elapsed.TotalSeconds -lt 15)
            if(!$ready -or !$p.Responding){throw "Timeout $case $step"}
            Start-Sleep -Milliseconds 370
            $name=if($i -gt 0 -and $step -eq '100'){"$case-return"}else{"$case-$step"}
            & "$PSScriptRoot/capture-window.ps1" -ProcessId $p.Id -File "$qa/$name.png"
            $i++
            if($scale){
                $bitmap=[Drawing.Bitmap]::FromFile("$qa/$name.png")
                try{
                    $height=switch($step){'175'{740} '200'{650} default{800}}
                    $actual=@((Import-Csv $trace).event -like 'viewport_*')[-1]
                    if($bitmap.Width -ne 12*[int]$step -or $bitmap.Height -ne $height*[int]$step/100 -or
                       $actual -ne "viewport_1200x${height}_${step}pct"){throw "Wrong DPI at $name"}
                }finally{$bitmap.Dispose()}
            }
        }
        "$case " + ((Import-Csv $trace).event -like 'viewport_*' -join ',')
    }finally{
        Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Stop-Process
    }
}
$qa
}finally{
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
