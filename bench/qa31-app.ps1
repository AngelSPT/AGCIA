<#
 qa31-app.ps1 - QA 31: control de una instancia AISLADA de agcia (estado/LOCALAPPDATA propios en C:\Users\angel\dev\qa31-in, tmux -L qa31t,
 helper aislado /tmp/qa31/helper-wrap.sh, CLAUDE_CONFIG_DIR=/tmp/qa31/cfg). Todas las ordenes salvo `fg` y las de entrada son SIN entrada de usuario.
 Uso: qa31-app.ps1 -Cmd <orden> -A 'arg|arg'
   start <exe> <state.json>     lanza la app (no roba el foco: solo informa quien tiene el primer plano)
   info                          pid, minimizada, primer plano, idle, bloqueado
   min | restore                 minimiza / restaura la ventana (ShowWindow sobre la propia ventana de la app; no es entrada)
   fg                            trae la app al primer plano SOLO si el usuario lleva >= 8 s sin tocar nada (si no, aborta)
   hist                          toasts del AUMID AGCIA en el centro de notificaciones (ToastNotificationManager.History)
   histclear                     vacia ese historial
   log [n]                       cola del agm.log de la instancia
   stop
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '[|]' })
. "$PSScriptRoot\focus.ps1"
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q31 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  public static long IdleMs() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return GetTickCount() - l.t; }
}
'@
$Dir = 'C:\Users\angel\dev\qa31-in'; $Sock = 'qa31t'; $PidFile = "$Dir\pid.txt"
function AppProc { Get-Process -Id ([int](Get-Content $PidFile)) -ErrorAction Stop }
function Win { [FG]::ByPid([uint32](AppProc).Id)[0] }
function Locked { [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
function Hist {
  [void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
  try { @([Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('AGCIA')) } catch { @() }
}
switch ($Cmd) {
  'start' {
    if (Locked) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state", "$Dir\local" -Force | Out-Null
    Copy-Item $A[1] "$Dir\state\state.json"
    wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_HELPER_BIN = '/tmp/qa31/helper-wrap.sh'; $env:AGM_STATS = '1'
    $env:CLAUDE_CONFIG_DIR = '/tmp/qa31/cfg'; $env:WSLENV = 'CLAUDE_CONFIG_DIR'
    if ($env:QA31_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:QA31_SCRIPT; $env:AGM_TEST_STEP_MS = '1200' }
    $p = Start-Process -FilePath $A[0] -PassThru
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 2
    "app pid=$($p.Id) fg_es_app=$([FG]::GetForegroundWindow() -eq $h)"
  }
  'info' {
    $h = Win
    "pid=$((AppProc).Id) minimizada=$([Q31]::IsIconic($h)) fg_es_app=$([FG]::GetForegroundWindow() -eq $h) fg=[$([FG]::Describe([FG]::GetForegroundWindow()))] idle=$([Q31]::IdleMs()/1000) s bloqueado=$(Locked)"
  }
  'min' { [void][Q31]::ShowWindow((Win), 6); Start-Sleep -Milliseconds 300; "minimizada=$([Q31]::IsIconic((Win)))" }
  'restore' { [void][Q31]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 300; "minimizada=$([Q31]::IsIconic((Win)))" }
  'fg' {
    if (Locked) { throw 'escritorio BLOQUEADO' }
    if ([Q31]::IdleMs() -lt 8000) { throw "USUARIO ACTIVO (idle $([Q31]::IdleMs()/1000) s): no se roba el foco" }
    $h = Win; if ([Q31]::IsIconic($h)) { [void][Q31]::ShowWindow($h, 9) }; Set-AppForeground $h 3; "fg_es_app=$([FG]::GetForegroundWindow() -eq $h)"
  }
  'hist' { $h = Hist; "n=$($h.Count)"; foreach ($t in $h) { "tag=$($t.Tag) grupo=$($t.Group)" } }
  'histclear' { try { [Windows.UI.Notifications.ToastNotificationManager]::History.Clear('AGCIA') } catch { "clear: $_" }; "n=$((Hist).Count)" }
  'log' { $n = if ($A.Count -gt 0 -and $A[0]) { [int]$A[0] } else { 30 }; Get-Content "$Dir\local\agm\logs\agm.log" -Tail $n -Encoding UTF8 }
  'stop' { Remove-Item Env:CLAUDE_CONFIG_DIR, Env:WSLENV, Env:AGM_HELPER_BIN, Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue; try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
}
