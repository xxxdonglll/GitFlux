# Rotate two to four local release builds through the same large working tree.
param(
    [string]$Baseline030,
    [Parameter(Mandatory)][Alias("Baseline040")][string]$Previous,
    [string]$Candidate=(Join-Path $PSScriptRoot '..\target\release\gitflux-bench.exe'),
    [string]$FirstLabel="030",
    [string]$SecondLabel="040",
    [string]$CandidateLabel="060",
    [string]$Baseline070,
    [ValidateRange(0,30)][int]$WarmReads=0,
    [ValidateRange(3,120)][int]$Rounds=30
)
$ErrorActionPreference='Stop'
$fixture=Join-Path $PSScriptRoot '..\target\examples\large'
if((git -C $fixture rev-parse HEAD) -ne '3dd9a009e02ff78f6f3b3ce34389190c275e12b8'){throw "Unexpected fixture"}
$builds=@($Previous,$Candidate) | ForEach-Object {(Get-Item -LiteralPath $_).FullName}
$labels=$SecondLabel,$CandidateLabel
if($Baseline030){
    $builds=@((Get-Item -LiteralPath $Baseline030).FullName)+$builds
    $labels=@($FirstLabel)+$labels
}
if($Baseline070){
    $builds+=(Get-Item -LiteralPath $Baseline070).FullName
    $labels+='070'
}
for ($i=0; $i -lt $Rounds; $i++) {
    for ($slot=0; $slot -lt $builds.Count; $slot++){
        $n=($slot+$i)%$builds.Count
        $lines=& $builds[$n] measure $fixture ($WarmReads+1)
        if ($LASTEXITCODE -or $lines.Length -ne ($WarmReads+2)){throw "Measurement failed"}
        foreach($record in ($lines | ConvertFrom-Csv)){
            if ($record.changes -ne '10100'){throw "Unexpected changes"}
            [pscustomobject]@{
                round=$i+1
                position=$slot+1
                build=$labels[$n]
                read=$record.run
                status_ms=$record.status_ms
                changes=$record.changes
            }
        }
    }
}
