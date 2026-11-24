<#
 dev40.ps1 - Story 40 (FR-27): comprobacion e2e AISLADA de "shell por defecto + Abrir Claude aqui" con un build test-hooks.
 Estado propio (-Root), socket tmux dev40t, helper inexistente (no toca hook.sock real). Sin entrada fisica: usa AGM_TEST_SCRIPT.
 Solo toca lo suyo: mata unicamente el servidor tmux del socket dev40t y su propio proceso agcia.
   .\dev40.ps1 -Exe <agcia.exe> [-Root C:\Users\angel\dev\dev40\run]
 Fases: A) carpeta nueva = bash, sin claude; B) 'Abrir Claude aqui' = 2o panel claude, mismo cwd; C) reinicio de la app
 (sesiones vivas): mismos PID; D) kill-server + reinicio: shell vuelve como shell (sin --continue) y claude con --continue.
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\dev40\run')
$ErrorActionPreference = 'Stop'
$Sock = 'dev40t'; $Proj = '/tmp/dev40proj'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
Set-Content "$Root\state\config.toml" "socket = `"$Sock`""
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/dev40/no-helper'
function Tmux([string]$fmt) { (wsl.exe -d Ubuntu -- tmux -L $Sock list-panes -a -F $fmt 2>&1) -join "`n" }
function Panes { Tmux '#{session_name} id=#{pane_id} pid=#{pane_pid} cmd=#{pane_current_command} cwd=#{pane_current_path}' }
# comando real de cada pane (y de sus hijos): solo los del socket dev40t
function Procs { $ids = ((Tmux '#{pane_pid} p') -split "`n" | ForEach-Object { ($_ -split ' ')[0] } | Where-Object { $_ -match '^\d+$' }); if ($ids) { (wsl.exe -d Ubuntu -- ps -o pid,ppid,args -p ($ids -join ',') --ppid ($ids -join ',')) -join "`n" } }
function Stop-App($p) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }; Start-Sleep 2 }
function Log { $f = "$Root\local\agm\logs\agm.log"; if (Test-Path $f) { Get-Content $f | Where-Object { $_ -match 'recuperacion|panel .* abierto|script:|terminal:' } | Select-Object -Last 12 } }
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; mkdir -p $Proj /tmp/dev40; true" | Out-Null
"== A) carpeta nueva =="
$p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru; Start-Sleep 9
Panes; "-- procesos"; Procs
Stop-App $p
"== B) Abrir Claude aqui (script: claude) =="
$env:AGM_TEST_SCRIPT = 'claude'; $env:AGM_TEST_STEP_MS = '2500'
$p = Start-Process $Exe -PassThru; Start-Sleep 14
Panes; "-- procesos"; Procs; Log
$B = Panes; Stop-App $p
Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS
"== C) reinicio con sesiones vivas =="
$p = Start-Process $Exe -PassThru; Start-Sleep 9
$C = Panes; $C; Log
"mismos PID (B vs C): " + ($B -eq $C)
Stop-App $p
"== D) kill-server + reinicio (tmux perdido) =="
wsl.exe -d Ubuntu -- tmux -L $Sock kill-server | Out-Null; Start-Sleep 1
$p = Start-Process $Exe -PassThru; Start-Sleep 14
Panes; "-- procesos"; Procs; Log
Stop-App $p
"== limpieza =="
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; rmdir $Proj; true" | Out-Null
"fin"
