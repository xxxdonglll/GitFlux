# Measures the synthetic large fixture only. The application and trace stay inside target.
param([ValidateRange(1,100)][int]$Rounds=30,[switch]$FilesView,[string]$Executable)
$eventName=if($FilesView){'file_rows_next_frame'}else{'status_loaded'}
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$repo=Join-Path $root 'target\examples\large'
if (!(Test-Path -LiteralPath "$repo\.git") -or (git -C $repo rev-parse HEAD) -ne '3dd9a009e02ff78f6f3b3ce34389190c275e12b8') {
    throw 'Expected the generated GitFlux large fixture under target\examples\large.'
}
foreach ($dir in 'target','target\examples','target\examples\large','target\examples\large\assets','target\examples\large\assets\0000'){
    if((Get-Item -LiteralPath (Join-Path $root $dir)).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Fixture contains a link'}
}
$runDir=Join-Path $root ("target\measure-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $runDir | Out-Null
$files=foreach ($i in 1..100){
    $p=Join-Path $repo ('assets\0000\item_{0:d6}.txt' -f $i)
    $clean="resource $i" + [char]10
    $initial=$clean + 'modified' + [char]10
    if (((Get-Item -LiteralPath $p).Attributes -band [IO.FileAttributes]::ReparsePoint) -or [IO.File]::ReadAllText($p) -cne $initial) {
        throw "Fixture differs from original generator output at $p"
    }
    [pscustomobject]@{Path=$p;Base=$clean;Initial=$initial}
}
function Get-ClockMilliseconds {
    return ([DateTime]::UtcNow - [DateTime]::UnixEpoch).TotalMilliseconds
}
function Wait-ForGitFluxStatus([double]$After,[int]$Count) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while($timer.Elapsed.TotalSeconds -lt 12){
        $trace=Get-ChildItem -LiteralPath $runDir -Filter 'timings-*.csv' | Select-Object -First 1
        if ($trace){
            $row=Import-Csv -LiteralPath $trace.FullName | Where-Object { $_.event -eq $eventName -and [double]$_.unix_ms -ge $After -and [int]$_.unstaged -eq $Count -and $_.staged -eq '0' } | Select-Object -First 1
            if($row){return $row}
        }
        Start-Sleep -Milliseconds 12
    }
    throw "Timeout waiting for $Count changes"
}
$oldHome=$env:GITFLUX_HOME
$oldTiming=$env:GITFLUX_TIMINGS
$env:GITFLUX_HOME=$runDir
$env:GITFLUX_TIMINGS='1'
$binary=Join-Path $runDir 'GitFlux.exe'
if (!$Executable) { $Executable=Join-Path $root 'target\release\gitflux.exe' }
Copy-Item -LiteralPath $Executable -Destination $binary
try {
    if($FilesView){ & $binary $repo --files }else{ & $binary $repo }
    Wait-ForGitFluxStatus 0 10100 | Out-Null
    $data=foreach ($i in 1..$Rounds){
        foreach ($f in $files){
            if([IO.File]::ReadAllText($f.Path) -cne $f.Initial){throw 'External edit detected'}
            [IO.File]::WriteAllText($f.Path,$f.Base)
        }
        Wait-ForGitFluxStatus (Get-ClockMilliseconds) 10000 | Out-Null
        foreach ($f in $files){
            if([IO.File]::ReadAllText($f.Path) -cne $f.Base){throw 'External edit detected'}
            [IO.File]::WriteAllText($f.Path,$f.Initial)
        }
        $start=Get-ClockMilliseconds
        $row=Wait-ForGitFluxStatus $start 10100
        [pscustomobject]@{run=$i;refresh_ms=[math]::Round(([double]$row.unix_ms-$start),2);changes=$row.unstaged}
    }
    $data | Export-Csv -LiteralPath "$runDir\refresh.csv"
    Write-Output $runDir
    $sorted=@($data.refresh_ms|Sort-Object)
    Write-Output "P95 $($sorted[[int][math]::Ceiling($Rounds*0.95)-1]) ms"
} finally {
    $env:GITFLUX_HOME=$oldHome
    $env:GITFLUX_TIMINGS=$oldTiming
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $binary | Stop-Process
    foreach ($f in $files){
        if([IO.File]::ReadAllText($f.Path) -ceq $f.Base){[IO.File]::WriteAllText($f.Path,$f.Initial)}
    }
}
