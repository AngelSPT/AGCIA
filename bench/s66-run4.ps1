param([Parameter(Mandatory)][string]$What, [string]$A1 = '')
$N = "$env:TEMP\agm-s66-new\agcia.exe"
$S = 'C:\Users\angel\dev\agm-s66\bench'
$env:S66_CWD = '/tmp/agm-s66/small'; $env:S66_HELPER = '/tmp/agm-s66/agm-helper'
function In([string]$c, [string]$a = '-') { & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$S\s66-in.ps1" -Cmd $c -A $a 2>&1 | Out-String -Stream | Where-Object { $_ } }
switch ($What) {
  'maxcycle' {
    In 'start' $N
    Start-Sleep 4
    In 'info' '3'
    "-- dividir x2"
    In 'key' 'ctrl+shift+d'; Start-Sleep 2
    In 'key' 'ctrl+shift+e'; Start-Sleep 3
    In 'shot' "$env:TEMP\agm-s66-split.png"
    Start-Sleep 10
    "-- ram inicial"
    In 'ram'
    In 'maxcycle' '50'
    Start-Sleep 5
    "-- ram final"
    In 'ram'
    In 'shot' "$env:TEMP\agm-s66-after.png"
    In 'stop'
  }
}
