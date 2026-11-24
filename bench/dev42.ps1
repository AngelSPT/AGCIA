<#
 dev42.ps1 - Story 42 (FR-28, S42, S63): e2e AISLADO del cierre por terminal («×», request_close_pane) con un build test-hooks.
 Estado propio (-Root), socket tmux dev42t, helper inexistente. Sin entrada fisica: usa AGM_TEST_SCRIPT (pasos `plus`, `labels`,
 `closepanereq[:id]` = «×» de la fila, `closepane[:id]` = cierre directo, `confirm:<tecla>`). Solo mata el servidor tmux dev42t y su proceso.
   .\dev42.ps1 -Exe <agcia.exe> [-Root C:\Users\angel\dev\dev42\run] [-Out C:\Users\angel\dev\dev42\caps]
 Fases: A) 3 terminales, uno con `sleep` en primer plano; B) «×» al ocupado -> dialogo S42 (captura), Cancelar lo deja vivo;
 C) «×» + confirmar mata SOLO esa sesion (PID de las demas intactos); D) «×» a un shell ocioso cierra sin preguntar;
 E) «×» del ultimo = cerrar pestana; F) carrera cerrar+«+»: nunca un nombre vivo duplicado; G) cerrar y reabrir restaura (mismos PID).
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\dev42\run', [string]$Out = 'C:\Users\angel\dev\dev42\caps', [int]$StepMs = 3500)
$ErrorActionPreference = 'Continue'
$Sock = 'dev42t'; $Proj = '/tmp/dev42proj'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local", $Out -Force | Out-Null
Set-Content "$Root\state\config.toml" "socket = `"$Sock`""
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/dev42/no-helper'
function Panes { (wsl.exe -d Ubuntu -- tmux -L $Sock list-panes -a -F '#{session_name} pid=#{pane_pid} cmd=#{pane_current_command}' 2>&1) -join "`n" }
function Stop-App($p) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }; Start-Sleep 2 }
function Log([string]$pat) { $f = "$Root\local\agm\logs\agm.log"; if (Test-Path $f) { Get-Content $f | Where-Object { $_ -match $pat } | Select-Object -Last 20 } }
function Run([string]$script, [int]$ms) {
  $env:AGM_TEST_SCRIPT = $script; $env:AGM_TEST_STEP_MS = "$ms"
  Start-Process $Exe -PassThru
}
function WaitLog([string]$pat, [int]$sec) { $t = [DateTime]::Now.AddSeconds($sec); while ([DateTime]::Now -lt $t) { if (Log $pat) { return $true }; Start-Sleep -Milliseconds 200 }; $false }
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; mkdir -p $Proj /tmp/dev42; true" | Out-Null
"== A) 3 terminales; el -1 con sleep en primer plano =="
$env:AGM_TEST_SCRIPT = 'plus,plus'; $env:AGM_TEST_STEP_MS = '2500'
$p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru; Start-Sleep 18; Stop-App $p
wsl.exe -d Ubuntu -- tmux -L $Sock send-keys -t dev42proj-1 'sleep 900' Enter | Out-Null; Start-Sleep 2
$A = Panes; $A
"== B) «×» al ocupado: dialogo S42; Cancelar lo deja vivo =="
Remove-Item "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue
$p = Run 'labels,closepanereq:1,labels,labels,confirm:escape,labels' $StepMs
if (WaitLog 'confirmaci.+n' 40) { Start-Sleep -Milliseconds 800; & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Out\01-dialogo-terminal.png" | Out-Host } else { "SIN dialogo" }
Start-Sleep 14; Log 'cerrar|etiquetas'; "tras cancelar:"; Panes; Stop-App $p
"== C) «×» + confirmar (Tab,Tab,Enter) mata SOLO su sesion =="
$B = Panes
$p = Run 'closepanereq:1,labels,confirm:tab,confirm:tab,confirm:enter,labels' $StepMs; Start-Sleep 30
Log 'cerrar|etiquetas|panel .* cerrado'; "tras confirmar:"; $C = Panes; $C
& "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Out\02-tras-cerrar.png" | Out-Host; Stop-App $p
"== D) «×» a un shell ocioso: sin dialogo =="
$p = Run 'labels,closepanereq:2,labels' $StepMs; Start-Sleep 20
Log 'cerrar|etiquetas|panel .* cerrado'; "tras cerrar el ocioso:"; $D = Panes; $D; Stop-App $p
"== E) «×» del ultimo (1 panel) = cerrar pestana =="
$p = Run 'labels,closepanereq:0,labels' $StepMs; Start-Sleep 18
Log 'cerrar|pestaña cerrada|etiquetas'; "tras cerrar el ultimo:"; Panes; Stop-App $p
"== F) carrera: cerrar y «+» enseguida (300 ms) =="
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null; Remove-Item "$Root\state\state.json" -ErrorAction SilentlyContinue
$env:AGM_TEST_SCRIPT = 'plus,plus,plus'; $env:AGM_TEST_STEP_MS = '2500'
$p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru; Start-Sleep 20; Stop-App $p
"antes:"; $F0 = Panes; $F0
$p = Run 'closepane:1,plus,closepane:2,plus,labels' 300; Start-Sleep 14
"despues:"; $F1 = Panes; $F1; Log 'panel .* (abierto|cerrado)'
"nombres duplicados vivos: " + (($F1 -split "`n" | ForEach-Object { ($_ -split ' ')[0] } | Group-Object | Where-Object Count -gt 1 | Measure-Object).Count)
Stop-App $p
"== G) reabrir restaura (mismos PID) =="
$G0 = Panes
$env:AGM_TEST_SCRIPT = 'labels'; $p = Start-Process $Exe -PassThru; Start-Sleep 12; $G1 = Panes
"mismos PID: " + ($G0 -eq $G1); Stop-App $p
"== limpieza =="
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; rmdir $Proj; true" | Out-Null
"fin"
