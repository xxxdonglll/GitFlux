# Capture only the client area of the specific test process, never the desktop.
param([Parameter(Mandatory)][int]$ProcessId,[Parameter(Mandatory)][string]$File)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
if(-not ('GitFluxWindow' -as [type])){
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GitFluxWindow {
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
 [StructLayout(LayoutKind.Sequential)] public struct Rect { public int X,Y,Width,Height;}
}
'@
}
$p=Get-Process -Id $ProcessId
if($p.ProcessName -notmatch '^(GitFlux|SourceTree)$'){throw 'Expected a GitFlux or Sourcetree test process'}
$handle=$p.MainWindowHandle
if(!$handle){throw 'No window'}
$before=[GitFluxWindow]::SetThreadDpiAwarenessContext([IntPtr](-4))
try{
    $r=[GitFluxWindow+Rect]::new()
    # A minimized or resizing test window can briefly return a zero-sized client.
    for($attempt=0;$attempt -lt 12;$attempt++){
        if(![GitFluxWindow]::GetClientRect($handle,[ref]$r)){throw 'No client area'}
        if($r.Width -gt 0 -and $r.Height -gt 0){break}
        Start-Sleep -Milliseconds 150
    }
    if($r.Width -le 0 -or $r.Height -le 0){throw 'Test window has no drawable client area'}
    $bitmap=[Drawing.Bitmap]::new($r.Width,$r.Height)
    try{
        $graphics=[Drawing.Graphics]::FromImage($bitmap)
        $dc=$graphics.GetHdc()
        try{if(![GitFluxWindow]::PrintWindow($handle,$dc,3)){throw 'Capture failed'}}
        finally{$graphics.ReleaseHdc($dc);$graphics.Dispose()}
        $bitmap.Save([IO.Path]::GetFullPath($File),[Drawing.Imaging.ImageFormat]::Png)
    }finally{$bitmap.Dispose()}
}finally{[void][GitFluxWindow]::SetThreadDpiAwarenessContext($before)}
