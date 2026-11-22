<#
 qa24-reduce.ps1 - QA 24: «reducir animaciones» de Windows (SPI_GETCLIENTAREAANIMATION).
 1) app en marcha con animaciones ON; 2) se pone OFF (SPI_SETCLIENTAREAANIMATION con UPDATEINIFILE|SENDCHANGE = WM_SETTINGCHANGE) y se comprueba que la app lo relee en caliente
 (AGM_STATS=1 imprime reducir_animaciones); 3) se vuelve a ON y se relee; 4) con OFF se arranca otra instancia y se comprueba la lectura al arrancar.
 SIEMPRE restaura el valor original (try/finally) y lo comprueba, incluida UserPreferencesMask. No toca ventana ni entrada: solo lee el log.
 Estado/log de prueba en -Root, socket qa24r.
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\qa24-reduce')
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class SpiQ {
  [DllImport("user32.dll", SetLastError=true)] static extern bool SystemParametersInfo(uint a, uint p, ref int v, uint f);
  [DllImport("user32.dll", SetLastError=true)] static extern bool SystemParametersInfo(uint a, uint p, IntPtr v, uint f);
  public static int Get() { int v = 1; SystemParametersInfo(0x1042, 0, ref v, 0); return v; }
  public static void Put(int on) { SystemParametersInfo(0x1043, 0, (IntPtr)on, 3); }
}
'@
function Mask { ((Get-ItemProperty 'HKCU:\Control Panel\Desktop' -Name UserPreferencesMask).UserPreferencesMask) -join ',' }
function Run-App($tag) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
  Start-Process -FilePath $Exe -ArgumentList '--cmd','bash','--no-tmux','--socket','qa24r' -PassThru
}
function LastStats { Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-String 'stats renders' | Select-Object -Last 1 | ForEach-Object { $_.Line } }
$orig = [SpiQ]::Get(); $mask0 = Mask
"original: SPI=$orig mask=$mask0"
$p = $null; $p2 = $null
try {
  $p = Run-App 'a'; Start-Sleep -Seconds 13
  "1) arranque con ON ($([SpiQ]::Get())): $(LastStats)"
  [SpiQ]::Put(0); Start-Sleep -Seconds 12
  "2) tras poner OFF (SPI=$([SpiQ]::Get())), sin reiniciar la app: $(LastStats)"
  $p2 = $null
  # instancia nueva con OFF: lectura al arrancar (estado propio distinto para no pisar el log)
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 2
  $p = Run-App 'b'; Start-Sleep -Seconds 13
  "3) arranque con OFF: $(LastStats)"
  [SpiQ]::Put(1); Start-Sleep -Seconds 12
  "4) tras volver a ON (SPI=$([SpiQ]::Get())), sin reiniciar: $(LastStats)"
} finally {
  [SpiQ]::Put($orig); Start-Sleep -Milliseconds 500
  foreach ($x in $p, $p2) { if ($x) { Stop-Process -Id $x.Id -Force -ErrorAction SilentlyContinue } }
  $now = [SpiQ]::Get(); $mask1 = Mask
  "RESTAURADO: SPI=$now (original $orig) mask=$mask1 (original $mask0) igual=$($now -eq $orig -and $mask1 -eq $mask0)"
}
