# Read-only QA for the extracted Windows preview, using only generated fixtures.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\history-"+[guid]::NewGuid()))).FullName
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
if ((Get-FileHash $exe).Hash -ne (Get-FileHash (Join-Path $root 'target\release\gitflux.exe')).Hash){throw 'Unexpected build'}
$oldHome=$env:GITFLUX_HOME
$oldTiming=$env:GITFLUX_TIMINGS
try{
    $env:GITFLUX_TIMINGS='1'
    $memory=foreach($case in 'million','million-unindexed','jump','compare'){
        $deep=$case -in 'jump','compare'
        $sample=if($deep){'daily'}else{$case}
        $fixture=Join-Path $root "target\examples\$sample"
        $expected=if($deep){'d8d8f8e3a6702949aec8b8b777f150e7dd5ebe36'}else{'200d46cc2b5742b35a57ca8a32d7da7d014024b4'}
        if((git -C $fixture rev-parse HEAD) -ne $expected){throw "Unexpected $sample"}
        if(!$deep -and ((Test-Path -LiteralPath "$fixture\.git\objects\info\commit-graph") -ne ($case -eq 'million'))){throw "Unexpected index for $case"}
        $env:GITFLUX_HOME=(New-Item -ItemType Directory -Path (Join-Path $qa $case)).FullName
        $arguments=@($fixture)
        $required=@('history_layout_ready','history_rows_next_frame')
        if($deep){
            $arguments+=@('--commit',(git -C $fixture rev-parse --short=12 'HEAD~245'))
            $required+='diff_model_ready'
        }
        if($case -eq 'compare'){
            $arguments+=@('--base',(git -C $fixture rev-parse 'HEAD~248'),'--compact')
            $required+='comparison_ready'
        }else{$required+='commit_details_ready'}
        try{
            & $exe @arguments
            $timer=[Diagnostics.Stopwatch]::StartNew()
            $peak=[long]0
            $privatePeak=[long]0
            $seen=$false
            do{
                Start-Sleep -Milliseconds 40
                $process=Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Select-Object -First 1
                if(!$process){continue}
                $peak=[math]::Max($peak,$process.PeakWorkingSet64)
                $privatePeak=[math]::Max($privatePeak,$process.PrivateMemorySize64)
                $trace=Get-ChildItem -LiteralPath $env:GITFLUX_HOME -Filter 'timings-*.csv' | Select-Object -First 1
                if(!$trace){continue}
                $events=Import-Csv -LiteralPath $trace.FullName
                if (@($required | Where-Object {$_ -notin $events.event}).Length -eq 0 -and $timer.Elapsed.TotalSeconds -gt 1.4){$seen=$true;break}
            }while($timer.Elapsed.TotalSeconds -lt 12)
            if(!$seen){throw "Missing events for $case in $qa"}
            Copy-Item -LiteralPath $trace.FullName -Destination "$qa\startup-$case.csv"
            [pscustomobject]@{
                sample=$case
                peak_working_set_mib=[math]::Round($peak/1MB,2)
                sampled_private_bytes_mib=[math]::Round($privatePeak/1MB,2)
                duration_ms=[math]::Round($timer.Elapsed.TotalMilliseconds,2)
            }
        }finally{Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Stop-Process}
    }
    $memory | Export-Csv -NoTypeInformation -LiteralPath "$qa\memory.csv"
    Write-Output $qa
}finally{
    $env:GITFLUX_HOME=$oldHome
    $env:GITFLUX_TIMINGS=$oldTiming
}
