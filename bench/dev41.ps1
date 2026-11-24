<#
 dev41.ps1 - Story 41 (FR-28, S63, S82): comprobacion e2e AISLADA de «varios terminales por carpeta» con un build test-hooks.
 Estado propio (-Root), socket tmux dev41t, helper inexistente. Sin entrada fisica: usa AGM_TEST_SCRIPT (pasos `plus`, `labels`,
 `focus:<id>`, `split:h`, `claude`, `sizes`). Solo mata el servidor tmux del socket dev41t y su propio proceso agcia.
   .\dev41.ps1 -Exe <agcia.exe> [-Root C:\Users\angel\dev\dev41\run] [-Out C:\Users\angel\dev\dev41\caps]
 Fases: A) 1 terminal = bash, sin lista; B) «+» x3 = 4 shells, etiquetas == tmux ls; C) reinicio: mismos PID y orden;
 D) split:h y Ctrl+Shift+D-equivalente crean SHELL (S82), `claude` crea claude; E) «+» hasta 10: sin degenerar (sizes).
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\dev41\run', [string]$Out = 'C:\Users\angel\dev\dev41\caps', [int]$StepMs = 2500)
$ErrorActionPreference = 'Stop'
$Sock = 'dev41t'; $Proj = '/tmp/dev41proj'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local", $Out -Force | Out-Null
Set-Content "$Root\state\config.toml" "socket = `"$Sock`""
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/dev41/no-helper'
function Panes { (wsl.exe -d Ubuntu -- tmux -L $Sock list-panes -a -F '#{session_name} pid=#{pane_pid} cmd=#{pane_current_command} cwd=#{pane_current_path}' 2>&1) -join "`n" }
function Stop-App($p) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }; Start-Sleep 2 }
function Log([string]$pat) { $f = "$Root\local\agm\logs\agm.log"; if (Test-Path $f) { Get-Content $f | Where-Object { $_ -match $pat } | Select-Object -Last 14 } }
function Run([string]$script, [int]$steps, [string]$shot) {
  if ($script) { $env:AGM_TEST_SCRIPT = $script; $env:AGM_TEST_STEP_MS = "$StepMs" } else { Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue }
  $p = Start-Process $Exe -PassThru; Start-Sleep -Seconds (8 + [int]($steps * $StepMs / 1000) + 3)
  if ($shot) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$shot.png") | Out-Host }
  $p
}
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; mkdir -p $Proj /tmp/dev41; true" | Out-Null
"== A) un terminal: sin lista, bash =="
$p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru; Start-Sleep 10
& "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Out\01-un-terminal.png" | Out-Host
Panes; Stop-App $p
"== B) «+» x3 =="
$p = Run 'plus,plus,plus,labels,sizes' 5 '02-cuatro-terminales'
Panes; Log 'etiquetas|panel .* abierto|sizes'
$B = Panes; Stop-App $p
"== C) reinicio: mismos PID y orden =="
$p = Run '' 0 '03-restaurado'
$C = Panes; $C; "mismos PID (B vs C): " + ($B -eq $C)
Stop-App $p
$p = Run 'labels,focus:1,labels' 3 '04-foco-fila-1'
Log 'etiquetas'; Stop-App $p
"== D) S82: split:h, split:v y claude =="
$p = Run 'split:h,split:v,claude,labels' 4 '05-split-y-claude'
Panes; Log 'etiquetas|panel .* abierto'; Stop-App $p
"== E) diez terminales =="
$p = Run 'plus,plus,plus,plus,plus,plus,plus,plus,labels,sizes' 10 '06-diez-terminales'
Panes; Log 'etiquetas|sizes|no cabe|limite'; Stop-App $p
"== limpieza =="
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; rmdir $Proj; true" | Out-Null
"fin"
