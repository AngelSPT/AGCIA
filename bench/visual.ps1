<#
 visual.ps1 - verificación visual de `claude` en AGCIA (story 06; también spike-gpui/spike-tauri con -App gpui|tauri). Lanza la app con
 1 terminal `claude` (cwd = repo, tmux con socket propio salvo -NoTmux) en modo remoto (--remote-file), conduce una sesión corta por
 fichero de comandos y captura PNGs con shot.ps1 en cada momento (arranque, streaming, respuesta, redimensionado pequeño/grande, menú `/`,
 doble ancho). Cierra la ventana al final con CloseMainWindow y lista procesos que quedan.
 Uso: .\visual.ps1 [-App agm|gpui|tauri] [-NoTmux] [-Exe ...\agcia.exe] -OutDir C:\...\shots
 Gasta 1 prompt corto de claude por ejecución.
#>
param([ValidateSet('agm','gpui','tauri')][string]$App = 'agm', [string]$Route = 'a', [string]$OutDir = 'C:\Users\angel\dev\shots', [string]$Prompt = 'responde solo con: hola mundo', [switch]$NoTmux,
      [string]$Exe = 'C:\Users\angel\dev\agm\target\release\agcia.exe', [string]$Cwd = '/home/angel/PROYECTOS/gestor-multiproyecto', [string]$Socket = 'agm06v')
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win { [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); }
'@
New-Item -ItemType Directory -Force $OutDir | Out-Null
$tag = if ($App -eq 'agm') { 'agm-' + $(if ($NoTmux) { 'notmux' } else { 'tmux' }) } elseif ($App -eq 'gpui') { "gpui-$Route" } else { 'tauri' }
$exe = if ($App -eq 'agm') { $Exe } elseif ($App -eq 'gpui') { 'C:\Users\angel\dev\agm\gpui\target\release\spike-gpui.exe' } else { 'C:\Users\angel\dev\agm\tauri\src-tauri\target\release\spike-tauri.exe' }
$pname = if ($App -eq 'agm') { 'agcia' } elseif ($App -eq 'gpui') { 'spike-gpui' } else { 'spike-tauri' }
$cmdf = "$OutDir\$tag-cmd.txt"; Set-Content $cmdf '' -Encoding ASCII
if ($App -eq 'agm') { wsl.exe -d Ubuntu -- tmux -L $Socket kill-server 2>$null } else { wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null; wsl.exe -d Ubuntu -- tmux -L agm-tauri kill-server 2>$null; wsl.exe -d Ubuntu -- pkill -x agm-helper 2>$null }
$args2 = if ($App -eq 'agm') { $x = @('--cmd','claude','--cwd',$Cwd,'--socket',$Socket,'--session',"$Socket-0",'--remote-file',$cmdf); if ($NoTmux) { $x += '--no-tmux' }; $x } elseif ($App -eq 'gpui') { @('--terminals','1','--cmd','claude','--route',$Route,'--bench','remote','--remote-file',$cmdf) } else { @('--terminals','1','--cmd','claude','--remote-file',$cmdf) }
$env:AGM_STATE_DIR = Join-Path $env:TEMP 'agm-test-state06'  # no tocar %APPDATA%\agm real
$env:LOCALAPPDATA = Join-Path $env:TEMP 'agm-test-local06'; New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null  # story 36: tampoco el %LOCALAPPDATA%\agm real (logs)
$p = Start-Process -FilePath $exe -ArgumentList $args2 -PassThru
function Send($line) { for ($k = 0; $k -lt 10; $k++) { try { Add-Content $cmdf $line -Encoding UTF8 -ErrorAction Stop; return } catch { Start-Sleep -Milliseconds 40 } } }
function Shot($n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$OutDir\$tag-$n.png" }
function Resize($w,$h) { $hw = (Get-Process -Id $p.Id).MainWindowHandle; [void][Win]::SetWindowPos($hw, [IntPtr]::Zero, 100, 50, $w, $h, 0x14) }
Start-Sleep 14; Shot '1-arranque'
Send "w $Prompt"
Start-Sleep -Milliseconds 700
Send 'w \r'
Start-Sleep -Milliseconds 1500; Shot '2-streaming'
Start-Sleep 1; Shot '2b-streaming'
Start-Sleep 9; Shot '3-respuesta'
Resize 1100 650; Start-Sleep 3; Shot '4-resize-pequena'
Resize 1700 1000; Start-Sleep 3; Shot '5-resize-grande'
Send 'w /'
Start-Sleep 2; Shot '6-menu-abierto'
Send 'w \e'
Start-Sleep 2; Shot '7-menu-cerrado'
$wide = ([char]0x65E5).ToString() + [char]0x672C + [char]0x8A9E + ' ' + [char]::ConvertFromUtf32(0x1F600) + ' ' + [char]0xF1 + ' AB'
Send "w $wide"
Start-Sleep 2; Shot '8-doble-ancho'
# cierre como lo haría el usuario
$ids = @((Get-Process -Id $p.Id).Id)
[void](Get-Process -Id $p.Id).CloseMainWindow()
Start-Sleep 5
"--- tras cerrar la ventana ($tag) ---"
Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -in 'spike-gpui','spike-tauri','agcia','OpenConsole','agm-helper' -or ($_.ProcessName -eq 'wsl' -and $_.StartTime -gt $p.StartTime) -or ($_.ProcessName -eq 'conhost' -and $_.StartTime -gt $p.StartTime) -or ($_.ProcessName -eq 'msedgewebview2' -and $_.StartTime -gt $p.StartTime) } | ForEach-Object { "{0} pid={1} start={2:HH:mm:ss}" -f $_.ProcessName, $_.Id, $_.StartTime }
"agm-helper en WSL:"; wsl.exe -d Ubuntu -- pgrep -a agm-helper
"tmux (esperado: las sesiones sobreviven):"; wsl.exe -d Ubuntu -- tmux -L $(if ($App -eq 'agm') { $Socket } elseif ($App -eq 'gpui') { 'agm' } else { 'agm-tauri' }) ls 2>&1
if ($App -eq 'agm') { wsl.exe -d Ubuntu -- tmux -L $Socket kill-server 2>$null }
if (-not (Get-Process -Id $p.Id -ErrorAction SilentlyContinue).HasExited -and (Get-Process -Id $p.Id -ErrorAction SilentlyContinue)) { "AVISO: el proceso principal sigue vivo tras CloseMainWindow; se mata"; Stop-Process -Id $p.Id -Force }
