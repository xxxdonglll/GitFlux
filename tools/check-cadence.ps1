$ErrorActionPreference='Stop'
. "$PSScriptRoot/scroll-cadence.ps1"
[double[]]$steady=0..1799 | ForEach-Object { $_*30000.0/1800 }
if (!(Get-ScrollCadence $steady).smooth) { throw 'Steady 60 FPS rejected' }
if ((Get-ScrollCadence $steady[1..1799]).smooth) { throw 'Fewer than 1800 frames' }
# Enough frames on average, but a pause in the middle or at either edge.
[double[]]$fast=0..2999 | ForEach-Object { $_*10 }
foreach ($range in @(,($fast[10..2999])) + @(,($fast[0..2990])) + @(,($fast[0..999]+$fast[1009..2999]))) {
    $result=Get-ScrollCadence $range
    if ($result.smooth -or $result.longest -ne 100) {throw 'Missed 100 ms pause'}
}
[double[]]$uneven=0..499 | ForEach-Object { $x=$_*60; $x; $x+5; $x+10; $x+15 }
if ((Get-ScrollCadence $uneven).smooth) {throw 'Missed repeated 45 ms gaps'}
'Verified cadence thresholds, boundary stalls and uneven frames'
