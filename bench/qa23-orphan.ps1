<# qa23-orphan.ps1 - QA 23: Ctrl+Shift+K con paneles extra (S43 «se reenganchan al reabrir la carpeta»). Necesita agcia.exe con test-hooks. Socket qa23o. #>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\qa23-orphan', [int]$StepMs = 1800)
function Tmux($a) { (& wsl.exe -d Ubuntu -- tmux -L qa23o @a 2>&1) -join "`n" }
function Run-App($script, $wait) {
  $env:AGM_TEST_SCRIPT = $script; $env:AGM_TEST_STEP_MS = "$StepMs"
  $p = Start-Process -FilePath $Exe -PassThru; try { Start-Sleep -Milliseconds ($StepMs * (($script -split ',').Count + 1) + $wait) } finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }; Start-Sleep 1 }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $log = "$Root\local\agm\logs\agm.log"
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa23o1' | Out-Null; Tmux @('kill-server') | Out-Null
Set-Content "$Root\state\config.toml" "cmd = `"bash`"`ncwd = `"/tmp/qa23o1`"`nsocket = `"qa23o`"`n" -Encoding ASCII
Run-App 'split:h:bash,type:sleep 777\r,sizes,detach:0' 3000
"--- tras Ctrl+Shift+K (detach) con 2 paneles:"; Tmux @('list-panes','-a','-F','#{session_name} #{pane_current_command}')
"--- estado guardado:"; (Get-Content "$Root\state\state.json" -Raw)
Run-App 'open:/tmp/qa23o1,sizes' 3000
"--- tras reabrir la carpeta (solo debe haber paneles en la vista):"; Select-String -Path $log -Pattern 'sizes|panel |sesion=' | Select-Object -Last 6 | ForEach-Object { $_.Line }
"--- sesiones vivas tras reabrir y cerrar la ventana:"; Tmux @('list-panes','-a','-F','#{session_name} #{pane_current_command}')
Run-App 'open:/tmp/qa23o1,split:h:bash,sizes' 3000
"--- tras reabrir + dividir (¿el panel nuevo reutiliza la sesion huerfana?):"; Select-String -Path $log -Pattern 'panel |sizes' | Select-Object -Last 6 | ForEach-Object { $_.Line }
Tmux @('list-panes','-a','-F','#{session_name} #{pane_current_command}')
Tmux @('kill-server') | Out-Null
