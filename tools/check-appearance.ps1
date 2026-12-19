# Test only a private copy, synthetic repository and isolated preferences at 100% DPI.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$qa=(New-Item -ItemType Directory -Path (Join-Path $root ("target\appearance-"+[guid]::NewGuid()))).FullName
$qa
$exe=Join-Path $qa 'GitFlux.exe'
Copy-Item -LiteralPath $Executable -Destination $exe
$sample=Join-Path $qa 'DialogTest'
& "$root\target\release\gitflux-bench.exe" sample $sample|Out-Null
if($LASTEXITCODE){throw 'Sample failed'}
. "$PSScriptRoot/probe-input.ps1"
$prior=@{}
foreach($key in 'GITFLUX_HOME','GITFLUX_TIMINGS','GITFLUX_DPI_TEST','GITFLUX_CASE'){
    $prior[$key]=[Environment]::GetEnvironmentVariable($key)
}
if(-not ('FluxCaptionProbe' -as [type])){
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FluxCaptionProbe {
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd,ref long point);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hwnd);
}
'@
}
function Test-CaptionHit([int]$X,[int]$Y,[int]$Expected){
    # WM_MOUSEMOVE updates GPUI's hover set. WM_NCHITTEST uses screen coordinates.
    Send-ProbeMessage 512 0 ($X+65536*$Y)
    Start-Sleep -Milliseconds 120
    $h=$p.MainWindowHandle
    $point=([long]$Y -shl 32) -bor $X
    if(![FluxCaptionProbe]::ClientToScreen($h,[ref]$point)){throw 'No caption'}
    $pos=[int](($point -band 65535) -bor (($point -shr 16) -band 0xffff0000L))
    $hit=[UIntPtr]::Zero
    if(![FluxTestInput]::SendMessageTimeoutW($h,132,0,$pos,2,1000,[ref]$hit)){throw 'No hit test response'}
    if($hit.ToUInt64() -ne $Expected){throw "Hit $X,$Y returned $hit instead of $Expected"}
}
function Assert-ProbeColor([string]$Name,[bool]$Dark){
    Save-ProbeWindow $Name
    $img=[Drawing.Bitmap]::FromFile("$qa/$Name.png")
    try{
        if($img.Width -ne 1200 -or $img.Height -ne 800){throw 'Requires 1200 x 800 at 100% DPI'}
        # The middle of the title bar and the empty toolbar area have independent caches.
        $top=$img.GetPixel(750,19)
        $tools=$img.GetPixel(750,93)
        if(($top.B -lt 100) -ne $Dark -or ($tools.R -lt 128) -ne $Dark){
            throw "Unexpected theme in $Name ($top, $tools)"
        }
    }finally{$img.Dispose()}
}
function Read-ProbeTheme {
    $prefs=Get-Content -Raw -LiteralPath "$qa/settings.json"|ConvertFrom-Json -AsHashtable
    if($prefs.projects[$sample].display.size -ne 14){throw 'Lost repository settings'}
    $prefs.theme
}
function Close-AppearanceProbe {
    Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|ForEach-Object {$_.Kill();$_.WaitForExit()}
}
function Open-AppearanceProbe {
    & $exe $sample
    Start-Sleep -Milliseconds 2100
    $proc=Get-Process -Name GitFlux -ErrorAction SilentlyContinue|Where-Object Path -eq $exe|Select-Object -First 1
    if(!$proc -or !$proc.MainWindowHandle){throw 'Missing test window'}
    $proc
}
function Open-DisplayPanel {
    Select-ProbeInput 1165 84 ''
    Start-Sleep -Milliseconds 550
    Select-ProbeInput 435 284 ''
}
try{
    $env:GITFLUX_HOME=$qa
    $env:GITFLUX_TIMINGS='1'
    $env:GITFLUX_CASE=$null
    $env:GITFLUX_DPI_TEST=$null
    # Legacy configuration with no global theme and a repository display override.
    @{projects=@{$sample=@{display=@{size=14}}}}|ConvertTo-Json -Depth 6|Set-Content -LiteralPath "$qa/settings.json"
    $p=Open-AppearanceProbe
    Assert-ProbeColor 'dark' $true
    Test-CaptionHit 60 18 1
    Test-CaptionHit 700 18 2
    Test-CaptionHit 700 2 12
    Test-CaptionHit 1115 18 8
    Test-CaptionHit 1149 18 9
    Test-CaptionHit 1183 18 20
    'Verified menu, drag region, top edge, minimize, maximize and close hit tests'
    Select-ProbeInput 60 18 ''
    Save-ProbeWindow 'menu'
    Select-ProbeInput 60 18 ''
    Open-DisplayPanel
    Save-ProbeWindow 'display'
    Test-CaptionHit 700 18 2
    Test-CaptionHit 1183 18 20
    Select-ProbeInput 444 314 ''
    Assert-ProbeColor 'preview-light' $false
    Send-ProbeMessage 256 27 0x00010001
    Send-ProbeMessage 257 27 0xc0010001
    Start-Sleep -Milliseconds 220
    Assert-ProbeColor 'escape' $true
    if((Read-ProbeTheme) -eq 'light'){throw 'Persisted preview'}
    Open-DisplayPanel
    Select-ProbeInput 444 314 ''
    Select-ProbeInput 879 606 ''
    Assert-ProbeColor 'light' $false
    if((Read-ProbeTheme) -ne 'light'){throw 'Light not saved'}
    Close-AppearanceProbe
    $second=Join-Path $qa 'SecondRepo'
    & "$root\target\release\gitflux-bench.exe" sample $second|Out-Null
    if($LASTEXITCODE){throw 'Second sample failed'}
    $saved=Get-Content -Raw -LiteralPath "$qa/settings.json"|ConvertFrom-Json -AsHashtable
    $saved.tabs=@($sample,$second)
    $saved|ConvertTo-Json -Depth 8|Set-Content -LiteralPath "$qa/settings.json"
    $p=Open-AppearanceProbe
    Assert-ProbeColor 'light-reopened' $false
    Open-DisplayPanel
    Select-ProbeInput 523 314 ''
    Select-ProbeInput 816 606 ''
    Assert-ProbeColor 'cancel' $false
    Select-ProbeInput 88 167 ''
    Select-ProbeInput 480 729 '保留提交草稿 GitFlux'
    Assert-ProbeColor 'draft' $false
    Open-DisplayPanel
    Select-ProbeInput 620 314 ''
    Select-ProbeInput 879 606 ''
    if((Read-ProbeTheme) -ne 'system'){throw 'System not saved'}
    Save-ProbeWindow 'system'
    Open-DisplayPanel
    Select-ProbeInput 523 314 ''
    Select-ProbeInput 879 606 ''
    if((Read-ProbeTheme) -ne 'dark'){throw 'Dark not saved'}
    Assert-ProbeColor 'dark-saved' $true
    'Verified preview, Esc, save, restart, cancel, all three themes and repository override'
    Select-ProbeInput 272 46 ''
    $p.Refresh()
    if($p.MainWindowTitle -ne 'SecondRepo - GitFlux'){throw 'Second tab not active'}
    Assert-ProbeColor 'second' $true
    Select-ProbeInput 120 46 ''
    $p.Refresh()
    if($p.MainWindowTitle -ne 'DialogTest - GitFlux'){throw 'First tab not restored'}
    Select-ProbeInput 88 167 ''
    Assert-ProbeColor 'draft-return' $true
    'Verified global theme across two tabs and preserved window titles'
    $h=$p.MainWindowHandle
    foreach($max in $true,$false){
        Send-ProbeMessage 163 2 0
        Start-Sleep -Milliseconds 500
        if([FluxCaptionProbe]::IsZoomed($h) -ne $max){throw 'Caption double click failed'}
    }
    'Verified caption maximize and restore'
    Send-ProbeMessage 274 0xf060 0
    if(!$p.WaitForExit(5000)){throw 'Close did not exit'}
    'Verified system close'
}finally{
    Close-AppearanceProbe
    foreach($key in $prior.Keys){[Environment]::SetEnvironmentVariable($key,$prior[$key])}
}
