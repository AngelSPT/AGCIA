<#
 dev114-keys.ps1 - story 114: el texto del filtro del arbol por el camino REAL de WM_CHAR/WM_KEYDOWN (PostMessage a NUESTRA ventana, sin teclado fisico).
 Escribe «tab» con el foco en el arbol (abre el filtro), Retroceso, Esc (cierra) y comprueba con capturas PrintWindow.
 Mismos requisitos que cap114.ps1 (/tmp/s114scene, /tmp/s114iso/agm-helper). Estado/LOCALAPPDATA propios, socket tmux s114k.
   .\dev114-keys.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-dev114k")
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class K114 { [DllImport("user32.dll", EntryPoint="PostMessageW")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); }
'@
New-Item -ItemType Directory -Force $Out | Out-Null
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/s114iso/agm-helper'
$env:AGM_TEST_STEP_MS = '1500'; $env:AGM_TEST_SCRIPT = 'focustree,expand:src'
$p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', '/tmp/s114scene/proj', '--socket', 's114k', '--session', 's114k-0') -PassThru
function Key($hw, [int]$vk) {
  [void][K114]::PostMessage($hw, 0x0100, [IntPtr]$vk, [IntPtr](1 -bor ([int]([uint32]0) -shl 16))); Start-Sleep -Milliseconds 60
  [void][K114]::PostMessage($hw, 0x0101, [IntPtr]$vk, [IntPtr]([int]0xC0000001)); Start-Sleep -Milliseconds 300
}
try {
  Start-Sleep -Seconds 8
  $hw = (Get-Process -Id $p.Id).MainWindowHandle
  if ($hw -eq 0) { throw 'sin ventana' }
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out '114-keys-0-antes.png')
  foreach ($c in 't', 'a', 'b') { [void][K114]::PostMessage($hw, 0x0102, [IntPtr][int][char]$c, [IntPtr]1); Start-Sleep -Milliseconds 120 }
  Start-Sleep -Milliseconds 700
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out '114-keys-1-tab.png')
  Key $hw 0x08   # Retroceso
  Start-Sleep -Milliseconds 500
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out '114-keys-2-ta.png')
  Key $hw 0x1B   # Esc cierra el filtro
  Start-Sleep -Milliseconds 500
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out '114-keys-3-cerrado.png')
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s114k kill-server 2>/dev/null; true' | Out-Null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
}
