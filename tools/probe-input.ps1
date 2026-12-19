if(-not ('FluxTestInput' -as [type])){
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FluxTestInput {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint timeout, out UIntPtr result);
}
'@
}
function Send-ProbeMessage([int]$Message,[int]$Key,[int]$Data) {
    $owner=0
    $result=[UIntPtr]::Zero
    $handle=$p.MainWindowHandle
    [void][FluxTestInput]::GetWindowThreadProcessId($handle,[ref]$owner)
    if($owner -ne $p.Id -or $p.Path -ne $exe -or $p.HasExited){throw 'Wrong test window'}
    if($Message -in 256,257){
        # GPUI dispatches key bindings in the message loop before WndProc.
        if(![FluxTestInput]::PostMessageW($handle,$Message,$Key,$Data)){throw 'Key event failed'}
    }elseif([FluxTestInput]::SendMessageTimeoutW($handle,$Message,$Key,$Data,2,1000,[ref]$result) -eq [IntPtr]::Zero){throw 'Unresponsive window'}
}
function Invoke-ProbeClick([int]$X,[int]$Y) {
    $pt=$X+65536*$Y
    Send-ProbeMessage 512 0 $pt
    Send-ProbeMessage 513 1 $pt
    Send-ProbeMessage 514 0 $pt
}
function Select-ProbeInput([int]$X,[int]$Y,[string]$Text) {
    Invoke-ProbeClick $X $Y
    Start-Sleep -Milliseconds 140
    foreach($letter in $Text.ToCharArray()){Send-ProbeMessage 258 ([int]$letter) 1}
    Start-Sleep -Milliseconds 250
}
function Show-ProbeMenu([int]$X,[int]$Y) {
    $pt=$X+65536*$Y
    Send-ProbeMessage 512 0 $pt
    Send-ProbeMessage 516 2 $pt
    Send-ProbeMessage 517 0 $pt
    Start-Sleep -Milliseconds 300
}
function Save-ProbeWindow([string]$Name) {
    & "$PSScriptRoot/capture-window.ps1" -ProcessId $p.Id -File "$qa/$Name.png"
}
