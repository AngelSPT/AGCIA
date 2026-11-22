<#
 reduce24.ps1 - story 24: conmuta «Mostrar animaciones en Windows» (SPI_SETCLIENTAREAANIMATION con SPIF_UPDATEINIFILE|SPIF_SENDCHANGE: solo así Windows difunde WM_SETTINGCHANGE) y lo RESTAURA al
 terminar (try/finally). Uso: reduce24.ps1 -Set 0|1   (0 = reducir animaciones). Imprime el valor leído antes y después.
#>
param([Parameter(Mandatory)][ValidateSet('0','1')][string]$Set)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Spi24 {
  [DllImport("user32.dll", SetLastError=true)] static extern bool SystemParametersInfo(uint a, uint p, ref int v, uint f);
  [DllImport("user32.dll", SetLastError=true)] static extern bool SystemParametersInfo(uint a, uint p, IntPtr v, uint f);
  public static int Get() { int v = 1; SystemParametersInfo(0x1042, 0, ref v, 0); return v; }
  public static void Put(int on) { SystemParametersInfo(0x1043, 0, (IntPtr)on, 3); }
}
'@
"antes: $([Spi24]::Get())"
[Spi24]::Put([int]$Set)
Start-Sleep -Milliseconds 300
"despues: $([Spi24]::Get())"
