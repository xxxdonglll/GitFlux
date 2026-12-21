# Requires the standard 1200 x 800 window at 100% scaling.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
foreach($key in 'GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_COMMON_DIR','GIT_OBJECT_DIRECTORY'){
    if(Test-Path "Env:$key"){throw 'Use a clean shell for the test repository'}
}
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\languages-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$sample=Join-Path $qa 'LanguageTest'
. "$PSScriptRoot/probe-input.ps1"
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE','GIT_CONFIG_GLOBAL','GIT_CONFIG_NOSYSTEM'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
function Open-LanguageProbe {
    & $exe $sample --files
    Start-Sleep -Milliseconds 1800
    $proc=Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Select-Object -First 1
    if(!$proc.MainWindowHandle -or 'viewport_1200x800_100pct' -notin (Import-Csv "$qa/timings-$($proc.Id).csv").event){throw 'Expected 1200x800 at 100%'}
    $proc
}
function Close-LanguageProbe {
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|ForEach-Object {$_.Kill();$_.WaitForExit()}
}
function Select-InterfaceLanguage([bool]$English) {
    Select-ProbeInput 67 753 ''
    Select-ProbeInput 300 264 ''
    Select-ProbeInput 620 303 ''
    Select-ProbeInput 580 $(if($English){376}else{345}) ''
}
function Assert-LanguageEvent([string]$Name) {
    $last=(Import-Csv "$qa/timings-$($p.Id).csv").event | Where-Object {$_ -like 'language_*'} | Select-Object -Last 1
    if($last -ne $Name){Save-ProbeWindow 'error';throw "Expected $Name, got $last"}
}
function Assert-LanguageSaved([string]$UI,[string]$AI) {
    $s=Get-Content -Raw -LiteralPath "$qa/settings.json"|ConvertFrom-Json
    if($s.language -ne $UI -or $s.ai_language -ne $AI -or $s.theme -ne 'dark'){
        Save-ProbeWindow 'unexpected'
        throw "Expected $UI/$AI, got $($s.language)/$($s.ai_language)"
    }
}
try{
    $env:GITFLUX_HOME=$qa
    $env:GITFLUX_TIMINGS='1'
    $env:GITFLUX_DPI_TEST=$null
    $env:GITFLUX_CASE=$null
    $env:GIT_CONFIG_GLOBAL='NUL'
    $env:GIT_CONFIG_NOSYSTEM='1'
    @{theme='dark';language='zh-CN';ai_language='zh-CN'}|ConvertTo-Json|Set-Content -LiteralPath "$qa/settings.json"
    & "$root\target\release\gitflux-bench.exe" sample $sample|Out-Null
    if($LASTEXITCODE){throw 'Sample failed'}
    $p=Open-LanguageProbe
    Select-ProbeInput 365 686 'Draft A'
    foreach($exit in 'cancel','escape','close'){
        Select-InterfaceLanguage $true
        Assert-LanguageEvent 'language_en'
        Assert-LanguageSaved 'zh-CN' 'zh-CN'
        switch($exit){
            'cancel' {Select-ProbeInput 855 663 ''}
            'close' {Select-ProbeInput 948 171 ''}
            'escape' {
                Send-ProbeMessage 256 27 0x00010001
                Send-ProbeMessage 257 27 0xc0010001
                Start-Sleep -Milliseconds 400
            }
        }
        Assert-LanguageEvent 'language_zh-CN'
    }
    Save-ProbeWindow 'restored'
    Select-InterfaceLanguage $true
    Save-ProbeWindow 'preview'
    $locked=[IO.File]::Open("$qa/settings.json", 'Open','Read','Read')
    try{
        Select-ProbeInput 934 663 ''
        Start-Sleep -Milliseconds 600
        Assert-LanguageSaved 'zh-CN' 'zh-CN'
        Assert-LanguageEvent 'language_en'
        Save-ProbeWindow 'retry'
    }finally{$locked.Dispose()}
    Select-ProbeInput 934 663 ''
    Start-Sleep -Milliseconds 600
    Assert-LanguageSaved 'en' 'zh-CN'
    Close-LanguageProbe
    $p=Open-LanguageProbe
    Save-ProbeWindow 'en'
    Select-ProbeInput 67 753 ''
    Select-ProbeInput 290 380 ''
    Select-ProbeInput 647 260 ''
    Select-ProbeInput 610 335 ''
    Save-ProbeWindow 'output'
    Select-ProbeInput 934 663 ''
    Start-Sleep -Milliseconds 600
    Assert-LanguageSaved 'en' 'en'
    Select-InterfaceLanguage $false
    Select-ProbeInput 934 663 ''
    Start-Sleep -Milliseconds 600
    Assert-LanguageSaved 'zh-CN' 'en'
    'Verified live preview, three rollback paths, failed save and retry, persistence and four UI/output combinations'
}finally{
    Close-LanguageProbe
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
