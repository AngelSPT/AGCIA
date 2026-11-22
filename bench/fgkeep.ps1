<#
 fgkeep.ps1 - mantiene la ventana de agcia en PRIMER PLANO mientras dura una medicion (story 36).
 Por que: GPUI limita a ~30 fps (intervalo minimo 33,3 ms, `inactive_frame_interval`) los fotogramas de una ventana que NO es la activa.
 Una app lanzada desde un script en segundo plano suele quedar inactiva y la medicion sale en el "modo lento" (`--bench latency` ~32-39 ms,
 `--bench throughput` 30 fps / p99 34-39 ms) aunque el codigo sea el mismo. Lanzar en paralelo a la medicion:
   Start-Process powershell -ArgumentList '-NoProfile','-File','.\fgkeep.ps1','-MaxSeconds','400'
 Solo fuerza el primer plano si el usuario lleva >= 8 s sin tocar nada (si no, lo omite y la medicion queda marcada como inactiva).
#>
param([int]$MaxSeconds = 420)
. "$PSScriptRoot\focus.ps1"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class ID36 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
# Mantiene la ventana de agcia en primer plano mientras dura la prueba, SOLO si el usuario lleva >= 8 s sin tocar nada.
$start = Get-Date; $forced = 0; $skipped = 0; $seen = $false
while (((Get-Date) - $start).TotalSeconds -lt $MaxSeconds) {
  Start-Sleep -Milliseconds 700
  $ps = @(Get-Process agcia -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero })
  if ($ps.Count -eq 0) { if ($seen) { break } else { continue } }
  $seen = $true
  $p = $ps[0]
  if ([FG]::GetForegroundWindow() -eq $p.MainWindowHandle) { continue }
  if ([ID36]::IdleSec() -lt 8) { $skipped++; continue }
  foreach ($a in 1..4) { if ([FG]::Force($p.MainWindowHandle, $a)) { $forced++; break } }
}
"primer plano forzado $forced veces; omitido por usuario activo $skipped veces"
