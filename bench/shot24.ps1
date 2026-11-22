<#
 shot24.ps1 - capturas de los 4 estados vacios de la story 24 (y la accion con foco/hover).
 Necesita un agcia.exe compilado con --features test-hooks (con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado).
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y socket propio dev24s: no toca estado, sockets ni helper reales.
 «Helper no instalado» se simula con AGM_TEST_HELPER_MISSING=1 (el helper instalado no se toca).
 Comprueba escritorio desbloqueado, usuario inactivo (-MinIdleSec) y que el primer plano no cambie a otra ventana.
   .\shot24.ps1 -Exe C:\x\agcia.exe -Scenario sinproyectos -Out C:\x\a.png
 Escenarios: sinproyectos, sinsesion, helper, arbolvacio, arbolilegible.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][ValidateSet('sinproyectos','sinsesion','sinsesion-tab','sinsesion-enter','helper','arbolvacio','arbolilegible')][string]$Scenario, [Parameter(Mandatory)][string]$Out,
  [string]$Root = 'C:\Users\angel\dev\dev24-run', [int]$MinIdleSec = 15, [int]$StepMs = 1500)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class G24 {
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
$idle = [G24]::IdleSec(); $fg0 = [G24]::FgPid()
"idle {0:N0} s; fg previo pid={1}" -f $idle, $fg0
if ($idle -lt $MinIdleSec) { throw "usuario activo (idle $idle s): no se lanza nada" }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_STEP_MS = "$StepMs"
$sock = 'dev24s'
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/dev24b /tmp/dev24e; rm -rf /tmp/dev24e/* ; printf "hola\n" > /tmp/dev24b/a.txt' | Out-Null
$cwd = '/tmp/dev24b'
switch ($Scenario) {
  'sinproyectos'  { $script = 'close:0' }
  'sinsesion'     { $script = 'type:exit\r' }
  'sinsesion-tab' { $script = 'type:exit\r,key:tab'; $Scenario = 'sinsesion' }
  'sinsesion-enter' { $script = 'type:exit\r,key:enter,type:echo OK24\r'; $Scenario = 'sinsesion' }
  'helper'        { $script = 'sizes'; $env:AGM_TEST_HELPER_MISSING = '1' }
  'arbolvacio'    { $script = 'sizes'; $cwd = '/tmp/dev24e' }
  'arbolilegible' { $script = 'sizes'; $cwd = '/tmp/dev24b' }   # se borra la carpeta con la app ya abierta
}
$args2 = @('--cmd', 'bash', '--cwd', $cwd, '--socket', $sock, '--session', 'dev24s-0')
$env:AGM_TEST_SCRIPT = $script
$p = Start-Process -FilePath $Exe -ArgumentList $args2 -PassThru
try {
  Start-Sleep -Seconds 4; $fg0 = [G24]::FgPid(); "primer plano de referencia: pid=$fg0"
  if ($Scenario -eq 'arbolilegible') { wsl.exe -d Ubuntu -- bash -c 'rm -rf /tmp/dev24b' | Out-Null }
  $n = ([regex]::Matches($script, ',').Count + 2); Start-Sleep -Milliseconds ($StepMs * $n + 3000)
  $fg = [G24]::FgPid()
  if ([G24]::IdleSec() -lt 5) { throw 'el usuario ha empezado a usar el equipo; se para' }
  $fgn = (Get-Process -Id $fg -ErrorAction SilentlyContinue).ProcessName
  "primer plano: pid=$fg ($fgn); app pid=$($p.Id)"
  if ($fg -ne $p.Id -and $fg -ne $fg0) { throw "el primer plano cambio a pid=$fg ($fgn); se para" }
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out $Out
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-Object -Last 12
}
