# Display timestamps, in milliseconds relative to the start of a 30 s run.
function Get-ScrollCadence {
    param([Parameter(Mandatory)][double[]]$Times)
    if ($Times.Length -lt 2) { throw 'Too few frames to measure cadence' }
    $gaps=[double[]]::new($Times.Length-1)
    for ($i=0;$i -lt $Times.Length;$i++){
        $t=$Times[$i]
        if (![double]::IsFinite($t) -or $t -lt 0 -or $t -ge 30000 -or
            ($i -gt 0 -and $t -le $Times[$i-1])) {throw 'Invalid display timeline'}
        if ($i -gt 0) { $gaps[$i-1]=[math]::Round($t-$Times[$i-1],3) }
    }
    [array]::Sort($gaps)
    $p95=$gaps[[math]::Ceiling(0.95*$gaps.Length)-1]
    $longest=[math]::Max($gaps[-1],[math]::Max($Times[0],30000-$Times[-1]))
    [pscustomobject]@{
        fps=[math]::Round($Times.Length/30,2)
        p95=$p95
        longest=[math]::Round($longest,3)
        smooth=($Times.Length -ge 1800 -and $p95 -le 33.3 -and $longest -lt 100)
    }
}
