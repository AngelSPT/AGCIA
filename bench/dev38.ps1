<#
 dev38.ps1 - Story 38 (barra de título propia, FR-26): arranca agcia (build test-hooks) AISLADO y comprueba el comportamiento de
 ventana SIN entrada física: todo se hace con mensajes enviados a NUESTRA ventana (SendMessage/PostMessage), nunca con el ratón
 ni el teclado del usuario. Estado: C:\Users\angel\dev\dev38-in (LOCALAPPDATA y AGM_STATE_DIR propios), socket tmux `dev38t`,
 helper del worktree AISLADO (AGM_HELPER_BIN=/tmp/dev38/agm-helper: XDG_RUNTIME_DIR temporal, nunca el hook.sock real).
 Uso: dev38.ps1 -Cmd start -A '<exe>' [-Env 'K=V|K=V']   (AGM_TITLEBAR=native = reversa a la barra nativa)
      dev38.ps1 -Cmd geom | hit | shot -A '<png>' | screen -A '<png>' | hover -A 'min|max|close|drag' | press -A 'close' | release
      dev38.ps1 -Cmd max | restore | inactive | active | syscmd -A 'close|min' | dpi | stop
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @(), [string]$Env = '')
$A = @($A | ForEach-Object { $_ -split '[|]' })
$Dir = 'C:\Users\angel\dev\dev38-in'; $Sock = 'dev38t'; $PidFile = "$Dir\pid.txt"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class D38 {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int cb; public R mon; public R work; public uint flags; }
  [StructLayout(LayoutKind.Sequential)] public struct P { public int x, y; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr MonitorFromWindow(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern bool GetMonitorInfo(IntPtr m, ref MI i);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII i);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int sz);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int sz);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static long Idle() { var i = new LII(); i.cb = 8; GetLastInputInfo(ref i); return (long)(GetTickCount() - i.t); }
  public static IntPtr L(int x, int y) { return (IntPtr)(((y & 0xFFFF) << 16) | (x & 0xFFFF)); }
}
'@
[void][D38]::SetProcessDPIAware()
function Hwnd { $id = [int](Get-Content $PidFile); $p = Get-Process -Id $id -ErrorAction Stop; for ($i = 0; $i -lt 40 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 250; $p.Refresh() }; $p.MainWindowHandle }
function Rect($r) { "{0},{1} {2}x{3}" -f $r.l, $r.t, ($r.r - $r.l), ($r.b - $r.t) }
function Geo($h) {
  $w = New-Object D38+R; $c = New-Object D38+R; $e = New-Object D38+R
  [void][D38]::GetWindowRect($h, [ref]$w); [void][D38]::GetClientRect($h, [ref]$c)
  $o = New-Object D38+P; [void][D38]::ClientToScreen($h, [ref]$o)
  [void][D38]::DwmGetWindowAttribute($h, 9, [ref]$e, 16)   # DWMWA_EXTENDED_FRAME_BOUNDS
  $mi = New-Object D38+MI; $mi.cb = 40; [void][D38]::GetMonitorInfo([D38]::MonitorFromWindow($h, 2), [ref]$mi)
  [pscustomobject]@{ win = $w; clientX = $o.x; clientY = $o.y; clientW = $c.r; clientH = $c.b; ext = $e; work = $mi.work; mon = $mi.mon; zoomed = [D38]::IsZoomed($h); dpi = [D38]::GetDpiForWindow($h) }
}
# Centro (px físicos, pantalla) de cada zona de la barra, según el DPI de la ventana.
function Zone($h, $name) {
  $g = Geo $h; $s = $g.dpi / 96.0; $by = $g.clientY + [int](16 * $s); $right = $g.clientX + $g.clientW
  switch ($name) {
    'close' { @(($right - [int](23 * $s)), $by) } 'max' { @(($right - [int](69 * $s)), $by) } 'min' { @(($right - [int](115 * $s)), $by) }
    'drag' { @(($g.clientX + [int](($g.clientW) / 2)), $by) } 'logo' { @(($g.clientX + [int](22 * $s)), $by) }
  }
}
function MoveTo($h, $x, $y) { $g = Geo $h; [void][D38]::SendMessage($h, 0x200, [IntPtr]0, [D38]::L($x - $g.clientX, $y - $g.clientY)) }   # WM_MOUSEMOVE (cliente)
function HT($h, $x, $y) { [int]([D38]::SendMessage($h, 0x84, [IntPtr]0, [D38]::L($x, $y))) }                                              # WM_NCHITTEST (pantalla)
function Shot($h, $out) {
  $r = New-Object D38+R; [void][D38]::GetWindowRect($h, [ref]$r); $w = $r.r - $r.l; $hh = $r.b - $r.t
  $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [void][D38]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$out ${w}x$hh"
}
switch ($Cmd) {
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state", "$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_HELPER_BIN = '/tmp/dev38/agm-helper'
    if ($Env) { foreach ($kv in ($Env -split '[|]')) { $k, $v = $kv -split '=', 2; Set-Item -Path "Env:$k" -Value $v } }
    $cwd = if ($A.Count -gt 1 -and $A[1]) { $A[1] } else { '/tmp/dev38/agcia' }
    $cmd = if ($env:DEV38_CMD) { $env:DEV38_CMD } else { 'bash' }
    $p = Start-Process -FilePath $A[0] -ArgumentList @('--cmd', $cmd, '--cwd', $cwd, '--socket', $Sock, '--session', 'dev38t-0') -PassThru
    $p.Id | Set-Content $PidFile; Start-Sleep -Seconds 3
    "app pid=$($p.Id) cwd=$cwd"
  }
  'geom' {
    $h = Hwnd; $g = Geo $h
    "ventana   : $(Rect $g.win)"; "cliente   : $($g.clientX),$($g.clientY) $($g.clientW)x$($g.clientH)"; "marco DWM : $(Rect $g.ext)"
    "area trab.: $(Rect $g.work)"; "monitor   : $(Rect $g.mon)"; "maximizada: $($g.zoomed)  dpi: $($g.dpi)"
    $cp = 0; [void][D38]::DwmGetWindowAttribute($h, 33, [ref]$cp, 4)   # DWMWA_BORDER_COLOR (34) no admite lectura (E_INVALIDARG)
    "DWM esquinas: $cp (2 = redondeadas; 0 = por defecto)"
    "titulo SO : $((Get-Process -Id ([int](Get-Content $PidFile))).MainWindowTitle)"
  }
  'hit' {
    # Mapa de WM_NCHITTEST (1 cliente, 2 CAPTION, 8 min, 9 MAX, 20 CLOSE, 10-17 bordes) en zonas de la barra y en los 8 bordes.
    $h = Hwnd; $g = Geo $h; $s = $g.dpi / 96.0
    foreach ($n in 'logo', 'drag', 'min', 'max', 'close') { $z = Zone $h $n; MoveTo $h $z[0] $z[1]; MoveTo $h $z[0] $z[1]; "{0,-6} ({1},{2}) -> {3}" -f $n, $z[0], $z[1], (HT $h $z[0] $z[1]) }
    $L = $g.win.l; $T = $g.win.t; $R = $g.win.r; $B = $g.win.b; $mx = [int](($L + $R) / 2); $my = [int](($T + $B) / 2)
    $pts = [ordered]@{ 'izq(+2)' = @(($L + 2), $my); 'der(-3)' = @(($R - 3), $my); 'inf(-2)' = @($mx, ($B - 2)); 'sup(y=T+2)' = @($mx, ($T + 2)); 'sup(y=T+4)' = @($mx, ($T + 4)); 'sup(y=T+7)' = @($mx, ($T + 7)); 'sup(y=T+10)' = @($mx, ($T + 10))
      'esq sup-izq' = @(($L + 2), ($T + 2)); 'esq sup-der' = @(($R - 3), ($T + 2)); 'esq inf-izq' = @(($L + 2), ($B - 2)); 'esq inf-der' = @(($R - 3), ($B - 2)); 'cliente' = @($mx, $my) }
    foreach ($k in $pts.Keys) { $pt = $pts[$k]; if ($pt[0] -ge $g.clientX -and $pt[1] -ge $g.clientY) { MoveTo $h $pt[0] $pt[1] }; "{0,-12} ({1},{2}) -> {3}" -f $k, $pt[0], $pt[1], (HT $h $pt[0] $pt[1]) }
  }
  'shot' { Shot (Hwnd) $A[0] }
  'screen' {
    $h = Hwnd; $r = New-Object D38+R; [void][D38]::GetWindowRect($h, [ref]$r); $m = 24; $w = $r.r - $r.l + 2 * $m; $hh = $r.b - $r.t + 2 * $m
    $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($r.l - $m, $r.t - $m, 0, 0, $bmp.Size)
    $g.Dispose(); $bmp.Save($A[0], [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$($A[0]) ${w}x$hh (margen $m px; incluye sombra/borde DWM)"
  }
  'hover' {   # WM_NCMOUSEMOVE sintetico con el codigo de zona (no mueve el cursor real)
    $h = Hwnd; $z = Zone $h $A[0]; $code = @{ min = 8; max = 9; close = 20; drag = 2 }[$A[0]]
    MoveTo $h $z[0] $z[1]; [void][D38]::SendMessage($h, 0xA0, [IntPtr]$code, [D38]::L($z[0], $z[1])); "hover $($A[0]) en ($($z[0]),$($z[1]))"
  }
  'press' {   # WM_NCLBUTTONDOWN sintetico (estado pulsado); `release` lo suelta FUERA del boton (cancela, no actua)
    $h = Hwnd; $z = Zone $h $A[0]; $code = @{ min = 8; max = 9; close = 20 }[$A[0]]
    [void][D38]::SendMessage($h, 0xA1, [IntPtr]$code, [D38]::L($z[0], $z[1])); "pulsado $($A[0])"
  }
  'release' { $h = Hwnd; $z = Zone $h 'drag'; [void][D38]::SendMessage($h, 0xA2, [IntPtr]0, [D38]::L($z[0], $z[1])); MoveTo $h $z[0] $z[1]; 'soltado fuera' }
  'max' { $h = Hwnd; [void][D38]::SendMessage($h, 0x112, [IntPtr]0xF030, [IntPtr]0); Start-Sleep -Milliseconds 600; 'SC_MAXIMIZE enviado' }
  'restore' { $h = Hwnd; [void][D38]::SendMessage($h, 0x112, [IntPtr]0xF120, [IntPtr]0); Start-Sleep -Milliseconds 600; 'SC_RESTORE enviado' }
  'inactive' { $h = Hwnd; [void][D38]::SendMessage($h, 0x6, [IntPtr]0, [IntPtr]0); Start-Sleep -Milliseconds 300; 'WM_ACTIVATE(inactiva) enviado' }
  'active' { $h = Hwnd; [void][D38]::SendMessage($h, 0x6, [IntPtr]1, [IntPtr]0); Start-Sleep -Milliseconds 300; 'WM_ACTIVATE(activa) enviado' }
  'syscmd' { $h = Hwnd; $c = @{ close = 0xF060; min = 0xF020 }[$A[0]]; [void][D38]::PostMessage($h, 0x112, [IntPtr]$c, [IntPtr]0); "SC $($A[0]) publicado" }
  'sysmenu' {   # SC_KEYMENU (= Alt+Espacio): abre el menu del sistema; captura de pantalla de la zona y lo cierra con WM_CANCELMODE
    $h = Hwnd; $r = New-Object D38+R; [void][D38]::GetWindowRect($h, [ref]$r); [void][D38]::PostMessage($h, 0x112, [IntPtr]0xF100, [IntPtr]32); Start-Sleep -Milliseconds 700
    $bmp = New-Object System.Drawing.Bitmap 420, 360; $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($r.l, $r.t, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($A[0], [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
    [void][D38]::SendMessage($h, 0x1F, [IntPtr]0, [IntPtr]0); "menu: captura $($A[0])"
  }
  'dpi' { $h = Hwnd; (Geo $h).dpi }
  'idle' { "{0} ms desde la ultima entrada fisica" -f [D38]::Idle() }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
}
