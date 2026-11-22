<# qa23-dpi.ps1 - QA 23: cambio de monitor/DPI. Mueve la ventana de UNA instancia propia entre monitores y compara DPI e iconos (WM_GETICON) antes/después. #>
param([Parameter(Mandatory)][string]$Exe, [string]$Root = 'C:\Users\angel\dev\qa23-dpi')
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class D23 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out int[] r);
}
'@
[void][D23]::SetProcessDPIAware()
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
$p = Start-Process -FilePath $Exe -ArgumentList '--cmd','bash','--no-tmux','--socket','qa23d' -PassThru
try {
  $h = [IntPtr]::Zero; foreach ($i in 1..40) { Start-Sleep -Milliseconds 250; $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero) { $h = $p.MainWindowHandle; break } }
  if ($h -eq [IntPtr]::Zero) { throw 'sin ventana' }
  Start-Sleep -Seconds 3
  function State($tag) { $dpi = [D23]::GetDpiForWindow($h); $s = [D23]::SendMessage($h, 0x7F, [IntPtr]0, [IntPtr]0); $b = [D23]::SendMessage($h, 0x7F, [IntPtr]1, [IntPtr]0); "{0}: dpi={1} icono_pequeño=0x{2:X} icono_grande=0x{3:X}" -f $tag, $dpi, $s.ToInt64(), $b.ToInt64() }
  State 'inicio'
  foreach ($sc in [System.Windows.Forms.Screen]::AllScreens) { "monitor {0} {1}x{2} en ({3},{4})" -f $sc.DeviceName, $sc.Bounds.Width, $sc.Bounds.Height, $sc.Bounds.X, $sc.Bounds.Y }
  foreach ($sc in [System.Windows.Forms.Screen]::AllScreens) {
    [void][D23]::SetWindowPos($h, [IntPtr]::Zero, $sc.Bounds.X + 80, $sc.Bounds.Y + 80, 900, 600, 0x14); Start-Sleep -Seconds 3
    State "en $($sc.DeviceName)"
  }
  $first = [System.Windows.Forms.Screen]::AllScreens[0]
  [void][D23]::SetWindowPos($h, [IntPtr]::Zero, $first.Bounds.X + 120, $first.Bounds.Y + 120, 900, 600, 0x14); Start-Sleep -Seconds 3
  State 'vuelta al primero'
  "proceso vivo: $(-not $p.HasExited)"
} finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
