<#
 shot25.ps1 - capturas antes/despues de la story 25 (árbol, visor, aviso de truncado, paleta con resultados y vacía).
 Necesita un agcia.exe compilado con --features test-hooks (con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado).
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y socket propio dev25s: no toca estado ni sockets reales.
 Crea el repo de prueba /tmp/dev25r con bench/mk25repo.sh (.rs, .py, .xml, .md, .json, .toml, .sh, .gitignore).
   .\shot25.ps1 -Exe C:\x\agcia.exe -Scenario arbol -Out C:\x\arbol.png
 Escenarios: arbol (carpetas expandidas, seleccion con foco), visor (árbol + visor), truncado (visor con aviso),
 paleta (Ctrl+Shift+P con consulta), vacia (paleta sin resultados).
 Comprueba escritorio desbloqueado, usuario inactivo (-MinIdleSec) y que el primer plano no cambie a otra ventana.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][ValidateSet('arbol','visor','truncado','paleta','vacia')][string]$Scenario, [Parameter(Mandatory)][string]$Out,
  [string]$Root = 'C:\Users\angel\dev\dev25-run', [int]$MinIdleSec = 15, [int]$StepMs = 1500)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class G25 {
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
$idle = [G25]::IdleSec(); $fg0 = [G25]::FgPid()
"idle {0:N0} s; fg previo pid={1}" -f $idle, $fg0
if ($idle -lt $MinIdleSec) { throw "usuario activo (idle $idle s): no se lanza nada" }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_STEP_MS = "$StepMs"
$R = '/tmp/dev25r'
wsl.exe -d Ubuntu -- bash "/mnt/c/Users/angel/dev/agm-dev25/bench/mk25repo.sh" $R | Out-Null
switch ($Scenario) {
  'arbol'    { $script = "expand:src,expand:src/modelo,expand:config,expand:docs,treeopen:src/modelo/cancion.rs,closefile" }
  'visor'    { $script = "expand:src,expand:config,expand:docs,treeopen:src/modelo/cancion.rs" }
  'truncado' { $script = "expand:docs,treeopen:docs/enorme.txt" }
  'paleta'   { $script = "expand:src,palette:cancion" }
  'vacia'    { $script = "palette:zzqx" }
}
$args2 = @('--cmd', 'bash', '--cwd', $R, '--socket', 'dev25s', '--session', 'dev25s-0')
$env:AGM_TEST_SCRIPT = $script
$p = Start-Process -FilePath $Exe -ArgumentList $args2 -PassThru
try {
  Start-Sleep -Seconds 4; $fg0 = [G25]::FgPid(); "primer plano de referencia: pid=$fg0"
  $n = ([regex]::Matches($script, ',').Count + 2); Start-Sleep -Milliseconds ($StepMs * $n + 2500)
  $fg = [G25]::FgPid()
  if ([G25]::IdleSec() -lt 5) { throw 'el usuario ha empezado a usar el equipo; se para' }
  $fgn = (Get-Process -Id $fg -ErrorAction SilentlyContinue).ProcessName
  "primer plano: pid=$fg ($fgn); app pid=$($p.Id)"
  if ($fg -ne $p.Id -and $fg -ne $fg0) { throw "el primer plano cambio a pid=$fg ($fgn); se para" }
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out
  Copy-Item "$Root\local\agm\logs\agm.log" ([IO.Path]::ChangeExtension($Out, 'log')) -ErrorAction SilentlyContinue
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- tmux -L dev25s kill-server 2>$null
}
