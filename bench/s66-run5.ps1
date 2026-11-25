param([Parameter(Mandatory)][string]$What)
$N = "$env:TEMP\agm-s66-hooks\agcia.exe"
$S = 'C:\Users\angel\dev\agm-s66\bench'
$LOG = "$env:TEMP\agm-s66-run\local\agm\logs\agm.log"
$env:S66_CWD = '/tmp/agm-s66/small'; $env:S66_HELPER = '/tmp/agm-s66/agm-helper'
function In([string]$c, [string]$a = '-') { & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$S\s66-in.ps1" -Cmd $c -A $a 2>&1 | Out-String -Stream | Where-Object { $_ } }
function KillMine { Get-CimInstance Win32_Process -Filter "Name='agcia.exe'" | Where-Object { $_.ExecutablePath -like '*agm-s66*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force } }
function Lg([string]$pat) { Get-Content $LOG -ErrorAction SilentlyContinue | Where-Object { $_ -match $pat } | Select-Object -Last 6 }
switch ($What) {
  'usage' {
    wsl.exe -d Ubuntu -- bash -c 'rm -rf /tmp/agm-s66-cache' | Out-Null
    "== arranque 1 (cache fria)"
    In 'start' $N; Start-Sleep 4
    "-- abrir panel (cache fria)"
    In 'key' 'ctrl+alt+u'; Start-Sleep 20
    Lg 'uso:|trabajo:'
    In 'shot' "$env:TEMP\agm-s66-uso1.png" | Out-Null
    "-- cerrar y reabrir (caliente, en memoria del helper)"
    In 'key' 'esc'; Start-Sleep 3
    In 'key' 'ctrl+alt+u'; Start-Sleep 10
    Lg 'uso:|trabajo:'
    In 'key' 'esc'; Start-Sleep 2
    "-- panel cerrado, 45 s en reposo"
    Start-Sleep 45
    Lg 'stats renders'
    In 'ram'
    In 'stop' | Out-Null; KillMine
    "== arranque 2 (cache en disco caliente, helper nuevo)"
    wsl.exe -d Ubuntu -- bash -c 'ls -la /tmp/agm-s66-cache/agcia 2>&1'
    In 'restart' $N; Start-Sleep 4
    In 'key' 'ctrl+alt+u'; Start-Sleep 12
    Lg 'uso:|trabajo:'
    In 'shot' "$env:TEMP\agm-s66-uso2.png" | Out-Null
    In 'key' 'esc'; Start-Sleep 1
    In 'stop' | Out-Null; KillMine
  }
}
