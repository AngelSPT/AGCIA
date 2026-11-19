<#
 visual.ps1 - verificación visual de `claude` en spike-gpui (rutas a/b) y spike-tauri. Lanza la app con 1 terminal `claude`
 en modo remoto (--remote-file), conduce una sesión corta por fichero de comandos y captura PNGs con shot.ps1 en cada momento.
 Uso: .\visual.ps1 -App gpui|tauri [-Route a|b] -OutDir C:\...\shots   (cierra la ventana al final con CloseMainWindow y lista procesos que quedan)
 Gasta 1 prompt corto de claude por ejecución.
#>
param([Parameter(Mandatory)][ValidateSet('gpui','tauri')][string]$App, [string]$Route = 'a', [string]$OutDir = 'C:\Users\angel\dev\shots', [string]$Prompt = 'responde solo con: hola mundo')
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win { [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f); }
'@
New-Item -ItemType Directory -Force $OutDir | Out-Null
$tag = if ($App -eq 'gpui') { "gpui-$Route" } else { 'tauri' }
$exe = if ($App -eq 'gpui') { 'C:\Users\angel\dev\gm-spike\gpui\target\release\spike-gpui.exe' } else { 'C:\Users\angel\dev\gm-spike\tauri\src-tauri\target\release\spike-tauri.exe' }
$pname = if ($App -eq 'gpui') { 'spike-gpui' } else { 'spike-tauri' }
$cmdf = "$OutDir\$tag-cmd.txt"; Set-Content $cmdf '' -Encoding ASCII
wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null; wsl.exe -d Ubuntu -- tmux -L agm-tauri kill-server 2>$null; wsl.exe -d Ubuntu -- pkill -x agm-helper 2>$null
$args2 = if ($App -eq 'gpui') { @('--terminals','1','--cmd','claude','--route',$Route,'--bench','remote','--remote-file',$cmdf) } else { @('--terminals','1','--cmd','claude','--remote-file',$cmdf) }
$p = Start-Process -FilePath $exe -ArgumentList $args2 -PassThru
function Send($line) { Add-Content $cmdf $line -Encoding UTF8 }
function Shot($n) { & "$PSScriptRoot\shot.ps1" -Name $pname -Out "$OutDir\$tag-$n.png" }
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
Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -in 'spike-gpui','spike-tauri','OpenConsole','agm-helper' -or ($_.ProcessName -eq 'wsl' -and $_.StartTime -gt $p.StartTime) -or ($_.ProcessName -eq 'conhost' -and $_.StartTime -gt $p.StartTime) -or ($_.ProcessName -eq 'msedgewebview2' -and $_.StartTime -gt $p.StartTime) } | ForEach-Object { "{0} pid={1} start={2:HH:mm:ss}" -f $_.ProcessName, $_.Id, $_.StartTime }
"agm-helper en WSL:"; wsl.exe -d Ubuntu -- pgrep -a agm-helper
"tmux (esperado: las sesiones sobreviven):"; wsl.exe -d Ubuntu -- tmux -L $(if ($App -eq 'gpui') { 'agm' } else { 'agm-tauri' }) ls 2>&1
if (-not (Get-Process -Id $p.Id -ErrorAction SilentlyContinue).HasExited -and (Get-Process -Id $p.Id -ErrorAction SilentlyContinue)) { "AVISO: el proceso principal sigue vivo tras CloseMainWindow; se mata"; Stop-Process -Id $p.Id -Force }
