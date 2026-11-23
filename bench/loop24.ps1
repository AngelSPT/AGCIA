<#
 loop24.ps1 - gate en bucle de la banda de panel muerto (story 24, seguimiento de QA 36): N pasadas de «exit» en un panel bash
 y cuenta cuántas veces la app detecta la muerte (log `proceso del panel terminado`). Sin capturas ni entrada real. Estado de
 prueba (-Root) y socket propio dev24l; no toca estado, sockets ni helper reales. Si una pasada falla, vuelca el log y el panel.
   .\loop24.ps1 -Exe C:\x\agcia.exe -Runs 30
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 30, [string]$Root = 'C:\Users\angel\dev\dev24-loop', [int]$WaitSec = 9, [switch]$Dump)
$sock = 'dev24l'; $ok = 0; $fail = 0
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/dev24l' | Out-Null
foreach ($i in 1..$Runs) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_STEP_MS = '1500'; $env:AGM_TEST_SCRIPT = 'type:exit\r'
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd','bash','--cwd','/tmp/dev24l','--socket',$sock,'--session','dev24l-0') -PassThru
  Start-Sleep -Seconds $WaitSec
  $log = Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue
  $hit = [bool]($log | Select-String 'proceso del panel terminado')
  if ($hit) { $ok++ } else {
    $fail++; "pasada $i SIN deteccion"
    if ($Dump) {
      $log | Select-Object -Last 25
      wsl.exe -d Ubuntu -- tmux -L $sock list-panes -a -F 'dead=#{pane_dead} status=[#{pane_dead_status}] signal=[#{pane_dead_signal}] pid=#{pane_pid} cmd=#{pane_current_command}'
      wsl.exe -d Ubuntu -- tmux -L $sock show-options -p -t '=dev24l-0:' | Out-String
      wsl.exe -d Ubuntu -- tmux -L $sock capture-pane -p -t '=dev24l-0:'
    }
  }
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
}
"ok=$ok fail=$fail"
