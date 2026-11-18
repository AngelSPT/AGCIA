# shot.ps1 - captura la ventana principal de un proceso a PNG (PrintWindow + CopyFromScreen de respaldo). Uso: shot.ps1 -Name spike-tauri -Out C:\tmp\a.png
param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][string]$Out)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Cap { [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }
'@
[void][Cap]::SetProcessDPIAware()
$p = Get-Process -Name $Name | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
$r = New-Object Cap+R; [void][Cap]::GetWindowRect($p.MainWindowHandle, [ref]$r)
$w = $r.r - $r.l; $h = $r.b - $r.t
$bmp = New-Object System.Drawing.Bitmap $w, $h; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
[void][Cap]::PrintWindow($p.MainWindowHandle, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose()
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); Write-Host "$Out ${w}x$h"
