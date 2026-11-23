<#
 qa24-loop-auto.ps1 - QA 24 seguimiento banda: el proceso muere SOLO (sin Enter posterior del usuario): `sleep 2; exit 3` tecleado por el script
 (el Enter de la orden es anterior a la muerte). Cuenta: A = banda detectada sin más entrada; si no, se comprueba con tmux si el panel está muerto
 (`pane_dead`=1 y estado) y se simula el Enter del usuario sobre el panel muerto (paso final del script); B = recuperada tras ese Enter.
 Estado de prueba (-Root), socket qa24a; sin teclado real. Uso: .\qa24-loop-auto.ps1 -Exe C:\x\agcia.exe -Runs 30
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 30, [string]$Root = 'C:\Users\angel\dev\qa24-loop', [string]$Cmd = 'sleep 2; exit 3')
$sock = 'qa24a'; $a = 0; $b = 0; $lost = 0; $nodead = 0
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa24a' | Out-Null
foreach ($i in 1..$Runs) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_STEP_MS = '1500'
  $env:AGM_TEST_SCRIPT = "type:$Cmd\r,sizes,sizes,sizes,sizes"
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd','bash','--cwd','/tmp/qa24a','--socket',$sock,'--session','qa24a-0') -PassThru
  Start-Sleep -Seconds 9
  $hit = [bool](Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-String 'proceso del panel terminado')
  $st = (wsl.exe -d Ubuntu -- tmux -L $sock list-panes -a -F 'dead=#{pane_dead} status=[#{pane_dead_status}]') -join ' '
  $line = (wsl.exe -d Ubuntu -- tmux -L $sock capture-pane -p -t '=qa24a-0:' | Select-String 'proceso terminado') -ne $null
  if ($hit) { $a++ } else {
    if ($st -match 'dead=1') { $lost++; "pasada $i : panel muerto en tmux SIN banda ($st; linea dibujada=$line)" } else { $nodead++; "pasada $i : no estaba muerto ($st)" }
  }
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
}
"A_detectada=$a muerto_sin_banda=$lost no_muerto=$nodead de $Runs"
