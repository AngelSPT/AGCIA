<#
 cap37.ps1 - capturas de TODAS las pantallas de v1 (story 37) con PrintWindow (sin entrada física, sin traer la ventana al frente).
 Necesita agcia.exe compilado con --features test-hooks (con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado) y `bench/cap37.sh prep` ya
 ejecutado en WSL (proyectos en /tmp/dev37 y helper AISLADO /tmp/dev37/agm-helper: nunca el hook.sock real ni sesiones reales de claude).
 Estado/LOCALAPPDATA propios (-Root) y socket tmux propio cap37t: no toca estado, sockets ni helper reales.
   .\cap37.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps [-Only 02-visor,03-editor]
 Aborta si el escritorio está bloqueado o el usuario lleva < -MinIdleSec s sin tocar nada (no se lanza ninguna ventana).
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string[]]$Only = @(), [string]$Root = "$env:TEMP\agm-cap37", [int]$MinIdleSec = 15, [int]$StepMs = 1500,
  [string]$Wsl = '/mnt/c/Users/angel/dev/dev37/bench/cap37.sh')
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class G37 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/dev37'
# nombre, cwd, script (AGM_TEST_SCRIPT), env extra, espera extra (ms), alimentar hooks, mensaje de ventana tras el script (maximize)
$sc = @(
  @{ n='01-pestanas-paneles';  cwd="$R/agcia";  s='split:h:bash,split:v:bash,open:/tmp/dev37/odoo-erp,open:/tmp/dev37/portal-web,activate:0,type:git log --oneline\r' },
  @{ n='02-arbol-visor';       cwd="$R/viewer"; s='expand:src,expand:src/modelo,expand:config,expand:docs,treeopen:src/modelo/cancion.rs' },
  @{ n='03-editor';            cwd="$R/viewer"; s='expand:src,treeopen:src/main.rs,edit,ecursor:12:5,etype:// editado en v1' },
  @{ n='04-editor-cierre-sucio'; cwd="$R/viewer"; s='expand:src,treeopen:src/main.rs,edit,ecursor:12:5,etype:// sin guardar,eexit' },
  @{ n='05-paleta';            cwd="$R/viewer"; s='expand:src,palette:cancion' },
  @{ n='06-paleta-sin-resultados'; cwd="$R/viewer"; s='palette:zzqx' },
  @{ n='07-panel-global-bandeja'; cwd="$R/agcia"; s='open:/tmp/dev37/odoo-erp,open:/tmp/dev37/portal-web,panel'; feed=$true; wait=6000 },
  @{ n='08-vacio-sin-proyectos'; cwd="$R/vacio"; s='close:0' },
  @{ n='09-vacio-sin-sesion';  cwd="$R/agcia";  s='type:exit\r' },
  @{ n='10-vacio-helper-no-instalado'; cwd="$R/viewer"; s='sizes'; env=@{ AGM_TEST_HELPER_MISSING='1' } },
  @{ n='11-vacio-arbol-vacio'; cwd="$R/vacio";  s='sizes' },
  @{ n='12-dialogo-cerrar-con-proceso'; cwd="$R/agcia"; s='type:sleep 600\r,closereq:0' },
  @{ n='13-panel-terminado-banda'; cwd="$R/agcia"; s='split:h:bash,type:exit\r' },
  @{ n='14-ventana-maximizada'; cwd="$R/agcia"; s='sizes'; max=$true },
  @{ n='15-panel-global-vacio'; cwd="$R/agcia"; s='panel' }
)
$Only = @($Only | ForEach-Object { $_ -split "," } | Where-Object { $_ })
if ($Only.Count) { $sc = @($sc | Where-Object { $Only -contains $_.n }) }
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($c in $sc) {
  $idle = [G37]::IdleSec()
  if ($idle -lt $MinIdleSec) { throw "usuario activo (idle $idle s): no se lanza nada" }
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  wsl.exe -d Ubuntu -- bash -c 'tmux -L cap37t kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = "$R/agm-helper"
  $env:AGM_TEST_STEP_MS = "$StepMs"; $env:AGM_TEST_SCRIPT = $c.s
  Remove-Item Env:AGM_TEST_HELPER_MISSING -ErrorAction SilentlyContinue
  if ($c.env) { foreach ($k in $c.env.Keys) { Set-Item -Path "Env:$k" -Value $c.env[$k] } }
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $c.cwd, '--socket', 'cap37t', '--session', 'cap37t-0') -PassThru
  try {
    Start-Sleep -Seconds 4
    if ($c.feed) { (& wsl.exe -d Ubuntu -- bash $Wsl feed) | Out-Host }
    $n = ([regex]::Matches($c.s, ',').Count + 2); $extra = if ($c.wait) { $c.wait } else { 0 }
    Start-Sleep -Milliseconds ($StepMs * $n + 2500 + $extra)
    if ($c.max) { $p.Refresh(); [void][G37]::PostMessage($p.MainWindowHandle, 0x112, [IntPtr]0xF030, [IntPtr]::Zero); Start-Sleep -Seconds 2 }
    if ([G37]::IdleSec() -lt 5) { throw 'el usuario ha empezado a usar el equipo; se para' }
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$($c.n).png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L cap37t kill-server 2>/dev/null; pkill -f "/tmp/dev37/agm-helper.real" 2>/dev/null; true' | Out-Null
    Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-String 'script: paso desconocido|panic|ERROR' | Select-Object -First 5 | ForEach-Object { "  log[$($c.n)]: $($_.Line)" }
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
