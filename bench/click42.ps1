<#
 click42.ps1 - Story 42: CLIC FISICO (mouse_event) en el «×» de una fila de la lista, en Cancelar y en «Cerrar y terminar» del dialogo S42. Estado aislado (-Root), socket qa41t.
 Coordenadas = las de las capturas de la ventana (PrintWindow, 1216x808 con la ventana por defecto).
   .\click42.ps1 -Exe <agcia.exe> -Root <dir> -Out <dir>
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Clk { [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }
'@
[void][Clk]::SetProcessDPIAware()
$Sock = 'dev42c'; $Proj = '/tmp/dev42cproj'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local", $Out -Force | Out-Null
Set-Content "$Root\state\config.toml" "socket = `"$Sock`""
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/dev42/no-helper'
function Panes { (wsl.exe -d Ubuntu -- tmux -L $Sock list-panes -a -F '#{session_name} cmd=#{pane_current_command}' 2>&1) -join ' | ' }
function Click([IntPtr]$h, [int]$x, [int]$y) {
  $r = New-Object Clk+R; [void][Clk]::GetWindowRect($h, [ref]$r)
  [void][Clk]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 300
  [Clk]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Clk]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Shot($p, $n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$n.png") | Out-Host }
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; mkdir -p $Proj /tmp/dev42; true" | Out-Null
$env:AGM_TEST_SCRIPT = 'plus,plus'; $env:AGM_TEST_STEP_MS = '2500'
$p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru; Start-Sleep 18; Stop-Process -Id $p.Id -Force; Start-Sleep 2
wsl.exe -d Ubuntu -- tmux -L $Sock send-keys -t dev42cproj-1 'sleep 900' Enter | Out-Null; Start-Sleep 2
"inicio: " + (Panes)
Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
$p = Start-Process $Exe -PassThru
try {
  Start-Sleep 10
  $h = Get-AppWindow $p; Set-AppForeground $h
  "foreground ok: " + ([FG]::GetForegroundWindow() -eq $h)
  Click $h 1186 132; Start-Sleep 3         # «×» de la fila 2 (sleep en primer plano)
  Shot $p 'k1-dialogo-clic'
  "con dialogo: " + (Panes)
  Click $h 610 465; Start-Sleep 3          # Cancelar
  "tras Cancelar: " + (Panes); Shot $p 'k2-cancelado'
  Click $h 1186 132; Start-Sleep 3
  Click $h 720 465; Start-Sleep 4          # Cerrar y terminar
  "tras confirmar: " + (Panes); Shot $p 'k3-confirmado'
  Click $h 1186 108; Start-Sleep 4         # «×» de la fila 1 (shell ocioso): sin dialogo
  "tras cerrar fila 1 ocioso: " + (Panes); Shot $p 'k4-ocioso'
  Get-Content "$Root\local\agm\logs\agm.log" | Where-Object { $_ -match 'cerrar|cerrado' } | Select-Object -Last 14
} finally {
  if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }
  Start-Sleep 2
  wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; rmdir $Proj 2>/dev/null; true" | Out-Null
}
