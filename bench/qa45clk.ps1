<#
 qa45clk.ps1 - QA story 45: CLIC FISICO (mouse_event) en la ventana de la app (pid en target\run\pid.txt de qa45.ps1) en (X, Y) relativos a la
 ventana (1216x808 por defecto, las coordenadas de las capturas PrintWindow). Espera hasta -WaitSec a que el usuario lleve >= 8 s sin tocar nada
 (GetLastInputInfo) y comprueba el primer plano; si no, NO hace clic y sale con codigo 3.
   .\qa45clk.ps1 -X 196 -Y 509 [-WaitSec 120] [-Probe]    (-Probe: solo informa de la inactividad)
#>
param([int]$X = 0, [int]$Y = 0, [int]$WaitSec = 120, [switch]$Probe)
. "$PSScriptRoot\focus.ps1"
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q45 { [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
 [StructLayout(LayoutKind.Sequential)] public struct I { public uint cb; public uint t; }
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref I p);
 public static uint Idle() { I i = new I(); i.cb = 8; GetLastInputInfo(ref i); return (uint)Environment.TickCount - i.t; } }
'@
[void][Q45]::SetProcessDPIAware()
if ($Probe) { "inactividad_ms=" + [Q45]::Idle(); exit 0 }
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { 'escritorio bloqueado'; exit 3 }
$sw = [Diagnostics.Stopwatch]::StartNew()
while ([Q45]::Idle() -lt 8000) { if ($sw.Elapsed.TotalSeconds -gt $WaitSec) { "usuario activo (inactividad {0} ms): NO se hace clic" -f [Q45]::Idle(); exit 3 }; Start-Sleep -Milliseconds 500 }
$p = Get-Process -Id ([int](Get-Content 'C:\Users\angel\dev\qa45\target\run\pid.txt'))
$h = Get-AppWindow $p; Set-AppForeground $h
if ([FG]::GetForegroundWindow() -ne $h) { 'no se logro el primer plano: NO se hace clic'; exit 3 }
$r = New-Object Q45+R; [void][Q45]::GetWindowRect($h, [ref]$r)
[void][Q45]::SetCursorPos($r.l + $X, $r.t + $Y); Start-Sleep -Milliseconds 300
[Q45]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q45]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
"clic fisico en ({0},{1}) ventana ({2},{3}) tras {4:N1} s de espera" -f $X, $Y, $r.l, $r.t, $sw.Elapsed.TotalSeconds
