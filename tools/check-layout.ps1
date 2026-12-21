# Run in a dedicated pwsh process. This script creates a disposable fixture and home.
param([Parameter(Mandatory)][string]$Executable,[ValidateSet('dark','light','system')][string]$Theme,[switch]$CompactDpi)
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
foreach($case in 'ime','files','history','select-file','search','options','display','tools','sync-options','ai','compact','home','small'){
    $env:GITFLUX_HOME=(New-Item -ItemType Directory -Path (Join-Path $qa $case)).FullName
    if($Theme){@{theme=$Theme}|ConvertTo-Json|Set-Content -LiteralPath "$env:GITFLUX_HOME/settings.json"}
    $env:GITFLUX_CASE=$case
    $scale=$case -in 'files','history','ime'
    $env:GITFLUX_DPI_TEST=if(!$scale){$null}elseif($CompactDpi){'compact'}else{'1'}
    $flags=@()
    if($case -ne 'home'){$flags+=$sample}
    if($case -in 'files','select-file','compact','small','ime'){$flags+='--files'}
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
                if(!(Test-Path -LiteralPath $trace)){continue}
                # A trace with only a header or one event is common during startup.
                # Force collection semantics so a scalar $false cannot count as one match.
                $events=@((Import-Csv $trace).event)
                if($scale){
                    $ready=@($events -like 'dpi_*').Count -gt $i -and
                        'diff_next_frame' -in $events -and ($case -ne 'ime' -or 'keyboard_verified' -in $events)
                    if($events -like 'input_probe_failed*'){throw "Input regression, inspect $trace"}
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
                    $width=1200
                    $height=switch($step){'175'{740} '200'{650} default{800}}
                    if($CompactDpi -and [int]$step -ge 150){
                        $width=900
                        $height=500
                    }
                    $actual=@((Import-Csv $trace).event -like 'viewport_*')[-1]
                    if($bitmap.Width -ne $width*[int]$step/100 -or $bitmap.Height -ne $height*[int]$step/100 -or
                       $actual -ne "viewport_${width}x${height}_${step}pct"){throw "Wrong DPI at $name"}
                }finally{$bitmap.Dispose()}
            }
        }
        $events=(Import-Csv $trace).event
        if($case -eq 'ime' -and ('ime_composition_verified' -notin $events -or 'ime_filter_verified' -notin $events -or 'list_check_all_verified' -notin $events -or 'menu_keys_verified' -notin $events -or 'keyboard_verified' -notin $events -or 'ime_dpi_verified' -notin $events -or @($events -eq 'ime_dpi_preedit_kept').Count -ne 5)){
            throw "IME or keyboard regression, inspect $trace"
        }
        if($case -eq 'small' -and !($events -like 'viewport_820x480_*')){throw "Wrong compact bounds"}
        "$case " + ((Import-Csv $trace).event -like 'viewport_*' -join ',')
    }finally{
        Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | ForEach-Object { $_.Kill(); $_.WaitForExit() }
    }
}
$qa
}finally{
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
