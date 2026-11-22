<#
 shot23.ps1 - capturas antes/despues de la story 23 (marco, paneles, selección del terminal, diálogo, paleta, árbol/visor).
 Necesita un agcia.exe compilado con --features test-hooks (con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado).
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y socket propio dev23s: no toca estado ni sockets reales.
 Comprueba escritorio desbloqueado, usuario inactivo (-MinIdleSec) y que el primer plano no cambie a otra ventana.
   .\shot23.ps1 -Exe C:\x\agcia.exe -Scenario marco -Out C:\x\marco.png
 Escenarios: marco (3 pestañas, 3 paneles, foco), sel (selección en el terminal), dialog (diálogo de cierre, solo "después"),
 paleta (Ctrl+Shift+P), visor (árbol + visor de código).
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][ValidateSet('marco','sel','dialog','paleta','visor')][string]$Scenario, [Parameter(Mandatory)][string]$Out,
  [string]$Root = 'C:\Users\angel\dev\dev23-run', [int]$MinIdleSec = 15, [int]$StepMs = 1500, [string]$Extra = '')
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class G23 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static uint FgPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$idle = [G23]::IdleSec(); $fg0 = [G23]::FgPid()
"idle {0:N0} s; fg previo pid={1}" -f $idle, $fg0
if ($idle -lt $MinIdleSec) { throw "usuario activo (idle $idle s): no se lanza nada" }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_STEP_MS = "$StepMs"
$A = '/home/angel/PROYECTOS/gestor-multiproyecto'; $B = '/tmp/dev23b'; $C = '/tmp/dev23c'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $B $C; printf 'hola\n' > $B/a.txt" | Out-Null
# texto de muestra con colores ANSI para el panel
$demo = 'printf "\\033[1;32mok\\033[0m  \\033[31mrojo\\033[0m \\033[33mamarillo\\033[0m \\033[34mazul\\033[0m \\033[35mmagenta\\033[0m \\033[36mcian\\033[0m \\033[90mgris-8\\033[0m  \\033[7minverso\\033[0m \\033[42;30mnegro-sobre-verde\\033[0m\n"; ls --color=always /home/angel/PROYECTOS/gestor-multiproyecto | head -8\r'
$remote = "$Root\remote.txt"
Set-Content -Path $remote -Value @("w $demo") -Encoding ASCII
switch ($Scenario) {
  'marco'  { $script = "open:$B,open:$C,activate:0,split:h:bash,split:v:bash,type:echo panel-con-foco\r,focus:0" }
  'sel'    { $script = "split:h:bash" }   # la selección se aplica por --remote-file (`sel c0 f0 c1 f1`)
  'dialog' { $script = "open:$B,split:h:bash,type:sleep 300\r,closereq:1" }
  'paleta' { $script = "palette:rs" }
  'visor'  { $script = "sizes,treeopen:crates/agm-core/src/model.rs" }
}
$args2 = @('--cmd', 'bash', '--cwd', $A, '--socket', 'dev23s', '--session', 'dev23s-0', '--remote-file', $remote)
$env:AGM_TEST_SCRIPT = $script
$p = Start-Process -FilePath $Exe -ArgumentList $args2 -PassThru
try {
  # Línea base del primer plano tras el transitorio del arranque (la consola de PowerShell/wsl.exe lo toca un instante).
  Start-Sleep -Seconds 4; $fg0 = [G23]::FgPid(); "primer plano de referencia: pid=$fg0"
  $n = ([regex]::Matches($script, ',').Count + 2); Start-Sleep -Milliseconds ($StepMs * $n + 2500)
  if ($Scenario -eq 'sel') { Add-Content -Path $remote -Value @('sel 0 5 40 8') -Encoding ASCII; Start-Sleep -Milliseconds 1500 }
  $fg = [G23]::FgPid()
  if ([G23]::IdleSec() -lt 5) { throw 'el usuario ha empezado a usar el equipo; se para' }
  $fgn = (Get-Process -Id $fg -ErrorAction SilentlyContinue).ProcessName
  "primer plano: pid=$fg ($fgn); app pid=$($p.Id)"
  if ($fg -ne $p.Id -and $fg -ne $fg0) { throw "el primer plano cambio a pid=$fg ($fgn); se para" }
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- tmux -L dev23s kill-server 2>$null
}
