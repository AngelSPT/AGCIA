<#
 qa41-click.ps1 - QA story 41: CLIC FISICO (mouse_event) en «+», en la columna de lista y en una fila. Estado aislado (-Root), socket qa41t.
 Coordenadas = las de las capturas de la ventana (PrintWindow, 1216x808 con la ventana por defecto).
   .\qa41-click.ps1 -Exe <agcia.exe> -Root <dir> -Out <dir>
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
$Sock = 'qa41t'; $Proj = '/tmp/qa41proj'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local", $Out -Force | Out-Null
Set-Content "$Root\state\config.toml" "socket = `"$Sock`""
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/qa41/no-helper'
$env:AGM_TEST_SCRIPT = ('labels,' * 14).TrimEnd(','); $env:AGM_TEST_STEP_MS = '3000'
function Panes { (wsl.exe -d Ubuntu -- tmux -L $Sock list-panes -a -F '#{session_name} cmd=#{pane_current_command}' 2>&1) -join ' | ' }
function Click([IntPtr]$h, [int]$x, [int]$y) {
  $r = New-Object Clk+R; [void][Clk]::GetWindowRect($h, [ref]$r)
  [void][Clk]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 300
  [Clk]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Clk]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Shot($p, $n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$n.png") | Out-Host }
wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; mkdir -p $Proj /tmp/qa41; true" | Out-Null
$p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru
try {
  Start-Sleep 9
  $h = Get-AppWindow $p; Set-AppForeground $h
  "foreground ok: " + ([FG]::GetForegroundWindow() -eq $h)
  "inicio: " + (Panes)
  Click $h 1070 82; Start-Sleep 4          # «+» de la cabecera (1 panel)
  "tras clic + cabecera: " + (Panes); Shot $p 'c1-mas-cabecera'
  Click $h 1050 82; Start-Sleep 4          # «+» de la columna (2 paneles)
  "tras clic + columna: " + (Panes); Shot $p 'c2-mas-columna'
  Click $h 1075 108; Start-Sleep 3         # fila 0
  Shot $p 'c3-fila-0'
  Click $h 1075 132; Start-Sleep 3         # fila 1
  Shot $p 'c4-fila-1'
  Click $h 1120 82; Start-Sleep 5          # «Abrir Claude aqui» de la columna
  "tras clic Claude: " + (Panes); Shot $p 'c5-claude'
  Start-Sleep 12
  Get-Content "$Root\local\agm\logs\agm.log" | Where-Object { $_ -match 'etiquetas|abierto' } | Select-Object -Last 14
} finally {
  if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force }
  Start-Sleep 2
  wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; rmdir $Proj 2>/dev/null; true" | Out-Null
}
