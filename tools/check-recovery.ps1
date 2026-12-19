# Verify a local preview using only disposable repositories and isolated preferences.
param([string]$Version='0.14.1')
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Unexpected version" }
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\recovery-"+[guid]::NewGuid()))).FullName
$pkg=Join-Path $root "dist\GitFlux-$Version-preview-win-x64.zip"
$hash=(Get-FileHash -LiteralPath $pkg).Hash
if((Get-Content -LiteralPath "$pkg.sha256").Split(' ')[0] -ne $hash){throw 'SHA mismatch'}
$destination=Join-Path $qa 'portable'
Expand-Archive -LiteralPath $pkg -DestinationPath $destination
$files=Get-ChildItem -File -LiteralPath $destination
if($files.Length -ne 4){throw 'Unexpected package contents'}
foreach ($name in 'GitFlux.exe','START.md','BUILD.txt','THIRD-PARTY.txt'){
    if ((Get-FileHash -LiteralPath (Join-Path $destination $name)).Hash -ne
        (Get-FileHash -LiteralPath (Join-Path $root "dist\GitFlux\$name")).Hash){throw "Mismatch in $name"}
}
$exe=Join-Path $destination 'GitFlux.exe'
if((Get-FileHash $exe).Hash -ne (Get-FileHash (Join-Path $root 'target\release\gitflux.exe')).Hash){throw 'binary mismatch'}
Get-Content "$destination\BUILD.txt"
$hash
$qa
function Invoke-FixtureGit {
    & git -C $fixture @args
    if ($LASTEXITCODE -ne 0) {throw "Fixture Git failed at $args"}
}
function Get-FixtureState {
    @(
        Invoke-FixtureGit rev-parse HEAD
        Invoke-FixtureGit status --porcelain=v2 --branch
        Invoke-FixtureGit ls-files --stage
        (Get-FileHash -LiteralPath $path).Hash
    ) -join [Environment]::NewLine
}
$oldHome=$env:GITFLUX_HOME
$oldTiming=$env:GITFLUX_TIMINGS
try {
    foreach($key in 'GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_COMMON_DIR','GIT_OBJECT_DIRECTORY'){
        if(Test-Path "Env:$key"){throw "Run from a clean shell without $key"}
    }
    foreach ($op in 'merge','rebase') {
        $fixture=(New-Item -ItemType Directory -Path (Join-Path $qa $op)).FullName
        $path=Join-Path $fixture 'test file.txt'
        Invoke-FixtureGit -c core.hooksPath=no-hooks init -q -b main
        Invoke-FixtureGit config core.hooksPath no-hooks
        Invoke-FixtureGit config user.name 'GitFlux QA'
        Invoke-FixtureGit config user.email 'qa@example.invalid'
        Invoke-FixtureGit config commit.gpgsign false
        Invoke-FixtureGit config core.autocrlf false
        foreach ($step in 'base','dev','main'){
            if($step -eq 'dev'){Invoke-FixtureGit switch -q -c dev}
            if($step -eq 'main'){Invoke-FixtureGit switch -q main}
            [IO.File]::WriteAllText($path,$step+[char]10)
            Invoke-FixtureGit add -- 'test file.txt'
            Invoke-FixtureGit commit -q -m $step
        }
        & git -C $fixture $op dev *> (Join-Path $qa "$op.log")
        if($LASTEXITCODE -eq 0 -or @(Invoke-FixtureGit ls-files -u).Count -ne 3){throw "Missing $op conflict"}
        $before=Get-FixtureState
        $env:GITFLUX_HOME=(New-Item -ItemType Directory -Path (Join-Path $qa "$op-config")).FullName
        $env:GITFLUX_TIMINGS='1'
        try {
            if($op -eq 'merge'){& $exe $fixture}else{& $exe $fixture --compact}
            $timer=[Diagnostics.Stopwatch]::StartNew()
            do {
                Start-Sleep -Milliseconds 120
                $trace=Get-ChildItem -LiteralPath $env:GITFLUX_HOME -Filter 'timings*.csv' | Select-Object -First 1
                if(!$trace){continue}
                $events=Import-Csv -LiteralPath $trace.FullName
                if(($events | Where-Object event -eq 'conflict_recovery_ready') -and
                   ($events | Where-Object { $_.event -eq 'file_rows_next_frame' -and $_.unstaged -eq '1' }) -and
                   ($events | Where-Object event -eq 'diff_model_ready')) {break}
            } while($timer.Elapsed.TotalSeconds -lt 12)
            if($timer.Elapsed.TotalSeconds -ge 12){throw "Recovery timeout for $op"}
            Copy-Item -LiteralPath $trace.FullName -Destination (Join-Path $qa "startup-$op.csv")
        } finally {
            Get-Process -Name GitFlux -ErrorAction SilentlyContinue | Where-Object Path -eq $exe | Stop-Process
        }
        if($before -cne (Get-FixtureState)){throw "Unexpected changes in $op"}
        Write-Output "Verified $op"
    }
} finally {
    $env:GITFLUX_HOME=$oldHome
    $env:GITFLUX_TIMINGS=$oldTiming
}
exit 0
