# Alternate whole processes, separating first invocation and same-session reads.
param(
    [Parameter(Mandatory)][string]$Previous,
    [string]$Candidate=(Join-Path $PSScriptRoot '..\target\release\gitflux-bench.exe'),
    [string]$PreviousLabel='090',[string]$CandidateLabel='0100',
    [ValidateRange(2,120)][int]$Rounds=30
)
$ErrorActionPreference='Stop'
$fixture=Join-Path $PSScriptRoot '..\target\examples\million-unindexed'
if((git -C $fixture rev-parse HEAD) -ne '200d46cc2b5742b35a57ca8a32d7da7d014024b4' -or
    (Test-Path "$fixture\.git\objects\info\commit-graph") -or (Test-Path "$fixture\.git\objects\info\commit-graphs")){
    throw 'Expected unindexed million-commit fixture'
}
for($i=0;$i -lt $Rounds;$i++){
    foreach($j in 0,1){
        $n=($i+$j)%2
        $file=@($Previous,$Candidate)[$n]
        $sw=[Diagnostics.Stopwatch]::StartNew()
        $rows=& $file measure $fixture 3
        $elapsed=[math]::Round($sw.Elapsed.TotalMilliseconds,2)
        if($LASTEXITCODE -or $rows.Count -ne 4){throw 'Missing measurement'}
        foreach($r in ($rows | ConvertFrom-Csv)){
            if($r.changes -ne '0'){throw 'Unexpected changes'}
            [pscustomobject]@{round=$i+1;position=$j+1;build=@($PreviousLabel,$CandidateLabel)[$n];read=$r.run;process_three_reads_ms=$elapsed;open_ms=$r.open_ms;history_graph_100_ms=$r.history_graph_100_ms}
        }
    }
}
