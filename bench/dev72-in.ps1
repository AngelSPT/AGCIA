<#
 dev72-in.ps1 - Story 72 (derivado de dev70-in.ps1): entrada REAL (SendInput/SetCursorPos/mouse_event) sobre una instancia de agcia con estado y socket propios
 para verificar la barra de las terminales (FR-54). Uso: dev72-in.ps1 -Cmd <orden> -A 'arg1|arg2|...'. Helper propio: $env:DEV72_HELPER (ruta WSL).
 Órdenes nuevas: mkfiles (largo.txt de 4000 líneas con líneas largas, corto.txt; en Windows y en /tmp/agm-d72/files de WSL) | col <x> <y0> <y1> (tramos de color de una columna del cliente) | rm (borra la carpeta de prueba).
 Coordenadas x,y en px LÓGICOS del área cliente. Antes de CADA inyección se exige que el primer plano sea la app; si no, se aborta.
 Estado: C:\Users\angel\dev\agm-d72run\run, socket agm-d72-t. Aislamiento: LOCALAPPDATA/AGM_STATE_DIR de prueba.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })   # con -File los argumentos van en una sola cadena separada por |
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q72 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint fl, uint dx, uint dy, uint d, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  public static void Sc(ushort sc, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = 8u | (up ? 2u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
}
'@
[void][Q72]::SetProcessDPIAware()
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class PW72 { [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static void Mouse(IntPtr h, uint m, int x, int y, bool left) { PostMessage(h, m, (IntPtr)(left ? 1 : 0), (IntPtr)((y << 16) | (x & 0xFFFF))); } }
'@
$Dir = 'C:\Users\angel\dev\agm-d72run\run'; $Sock = 'agm-d72-t'; $PidFile = "$Dir\pid.txt"
$CwdS = if ($env:DEV72_CWD) { $env:DEV72_CWD } else { 'C:\Users\angel\dev\agm-d72run\files' }
$QCMD = if ($env:DEV72_CMD) { $env:DEV72_CMD } else { 'bash' }
$SC = @{ ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; backspace=0x0E; delete=0x53; tab=0x0F; space=0x39; enter=0x1C; left=0x4B; right=0x4D; home=0x47; end=0x4F; pageup=0x49; pagedown=0x51; up=0x48; down=0x50; '1'=2;'2'=3;'3'=4;'4'=5;'5'=6;'6'=7;'7'=8;'8'=9;'9'=0x0A;'0'=0x0B;'-'=0x35;'.'=0x34
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard { $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }; $h }
# Comprobación estricta justo antes de PULSAR (botón/tecla): si otra ventana (p. ej. otra instancia de prueba) tiene el
# primer plano, se aborta sin pulsar. Los «soltar» se envían siempre (nunca queda un botón colgado).
function Strict { if ([FG]::GetForegroundWindow() -ne (Win)) { throw 'ABORTA: primer plano perdido justo antes de pulsar' } }
function Scale { $h = Win; [Q72]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object Q72+POINT; [void][Q72]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { $h = Guard; $s = Scale; $o = ClientOrigin; [void][Q72]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)) }
function KeyCombo([string]$combo) {
  $keys = $combo.ToLower().Split('+'); $codes = $keys | ForEach-Object { if (-not $SC.ContainsKey($_)) { throw "tecla desconocida $_" }; [uint16]$SC[$_] }
  [void](Guard)
  Strict; foreach ($c in $codes) { [Q72]::Sc($c, $false); Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($codes); foreach ($c in $codes) { [Q72]::Sc($c, $true); Start-Sleep -Milliseconds 25 }
}
function Shot([string]$out) {
  $h = Win; $r = New-Object Q72+RECT; [void][Q72]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $dc = $g.GetHdc(); [void][PW72]::PrintWindow($h, $dc, 3); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class IdlQ72 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double Sec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class CurQ72 {
  [StructLayout(LayoutKind.Sequential)] public struct PT { public int x, y; }
  [StructLayout(LayoutKind.Sequential)] public struct CI { public int cb; public int fl; public IntPtr h; public PT p; }
  [DllImport("user32.dll")] public static extern bool GetCursorInfo(ref CI c);
  [DllImport("user32.dll")] public static extern IntPtr LoadCursor(IntPtr i, IntPtr id);
  public static string Name() { var c = new CI(); c.cb = Marshal.SizeOf(typeof(CI)); GetCursorInfo(ref c);
    foreach (var kv in new[]{ new[]{"ARROW","32512"}, new[]{"IBEAM","32513"}, new[]{"HAND","32649"}, new[]{"SIZEWE","32644"}, new[]{"SIZENS","32645"}, new[]{"WAIT","32514"} })
      if (LoadCursor(IntPtr.Zero, (IntPtr)int.Parse(kv[1])) == c.h) return kv[0];
    return "OTRO(" + c.h + ")"; }
}
'@
function WRect { $h = Win; $r = New-Object Q72+RECT; [void][Q72]::GetWindowRect($h, [ref]$r); $c = New-Object Q72+RECT; [void][Q72]::GetClientRect($h, [ref]$c); "ventana ($($r.l),$($r.t)) $($r.r-$r.l)x$($r.b-$r.t) fisicos; cliente $($c.r)x$($c.b); zoomed=$([Q72]::IsZoomed($h)) escala=$(Scale)" }
switch ($Cmd) {
  'wrect' { WRect }
  'winsize' { # winsize w h : tamano de CLIENTE en px logicos
    $h = Win; [void][Q72]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300; $r = New-Object Q72+RECT; [void][Q72]::GetWindowRect($h, [ref]$r); $c = New-Object Q72+RECT; [void][Q72]::GetClientRect($h, [ref]$c)
    $dx = ($r.r-$r.l) - $c.r; $dy = ($r.b-$r.t) - $c.b; $s = Scale
    [void][Q72]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, [int]([double]$A[0]*$s)+$dx, [int]([double]$A[1]*$s)+$dy, 4); Start-Sleep -Milliseconds 800; WRect }
  'winpos' { $h = Win; $r = New-Object Q72+RECT; [void][Q72]::GetWindowRect($h, [ref]$r); [void][Q72]::SetWindowPos($h, [IntPtr]::Zero, [int]$A[0], [int]$A[1], $r.r-$r.l, $r.b-$r.t, 4); Start-Sleep -Milliseconds 400; WRect }
  'max' { [void][Q72]::ShowWindow((Win), 3); Start-Sleep -Milliseconds 900; WRect }
  'restore' { [void][Q72]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 900; WRect }
  'probe' { # probe x|y|nombre... (varios separados por ;) : mueve, esperza y lee el cursor del sistema
    foreach ($spec in ($A -join '|' -split ';')) { $q = $spec -split '\|'; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 500; MoveTo ([double]$q[0]+1) ([double]$q[1]); Start-Sleep -Milliseconds 400; "$($q[2]) ($($q[0]),$($q[1])): $([CurQ72]::Name())" } }
  'cursor' { Start-Sleep -Milliseconds 250; "cursor=" + [CurQ72]::Name() }
  'idle' { "idle {0:N0} s; LogonUI={1}" -f [IdlQ72]::Sec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local",$CwdS -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L agm-d72-t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "cmd = `"$QCMD`"`ncwd = '$CwdS'`nsocket = `"$Sock`"`n" -Encoding ASCII
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_HELPER_BIN = $(if ($env:DEV72_HELPER) { $env:DEV72_HELPER } else { '/tmp/agm-d72/agm-helper' }); if ($env:DEV72_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV72_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    # sin argumentos de CLI la app PERSISTE su estado (con --cwd/--session no lo hace): `start <exe> persist` usa solo config.toml
    $argl = if ($A.Count -gt 1 -and $A[1] -eq 'persist') { @() } else { @('--cmd',$QCMD,'--cwd',$CwdS,'--socket',$Sock,'--session','agm-d72-t-0') }
    $p = if ($argl.Count) { Start-Process -FilePath $A[0] -ArgumentList $argl -PassThru } else { Start-Process -FilePath $A[0] -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'kill' { # mata SOLO la app (no tmux): simula cerrar la ventana
    Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1; 'app cerrada (tmux intacto)' }
  'restart' { # reabre la app con el estado existente (sin borrar nada); A[0] = exe
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_HELPER_BIN = $(if ($env:DEV72_HELPER) { $env:DEV72_HELPER } else { '/tmp/agm-d72/agm-helper' }); if ($env:DEV72_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV72_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    $p = Start-Process -FilePath $A[0] -PassThru; $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h; "app pid=$($p.Id)" }
  'shot' { [void](Guard); Shot $A[0] }
  # --- Entrada por mensajes a NUESTRA ventana (PostMessage): no depende del primer plano ni puede caer en otra ventana.
  'pdrag' { # pdrag x0 y0 y1 y2 ... : pulsa en (x0,y0), recorre los y (misma x) en pasos y suelta en el último
    $h = Win; $s = Scale; $x = [int]([double]$A[0]*$s); $ys = @($A[1..($A.Count-1)] | ForEach-Object { [int]([double]$_*$s) })
    [PW72]::Mouse($h, 0x200, $x, $ys[0], $false); Start-Sleep -Milliseconds 60
    [PW72]::Mouse($h, 0x201, $x, $ys[0], $true); Start-Sleep -Milliseconds 30
    $prev = $ys[0]
    foreach ($y in $ys[1..($ys.Count-1)]) { foreach ($k in 1..3) { [PW72]::Mouse($h, 0x200, $x, [int]($prev + ($y-$prev)*$k/3), $true); Start-Sleep -Milliseconds 8 }; $prev = $y; Start-Sleep -Milliseconds 15 }
    Start-Sleep -Milliseconds 30; [PW72]::Mouse($h, 0x202, $x, $prev, $false); Start-Sleep -Milliseconds 60; [PW72]::Mouse($h, 0x200, $x, $prev, $false); 'pdrag ok' }
  'pdragxy' { # pdragxy x0 y0 x1 y1 : arrastre recto por mensajes (fila del árbol a la terminal, selección hacia el borde)
    $h = Win; $s = Scale; $p = @($A | ForEach-Object { [int]([double]$_*$s) })
    [PW72]::Mouse($h, 0x200, $p[0], $p[1], $false); Start-Sleep -Milliseconds 80; [PW72]::Mouse($h, 0x201, $p[0], $p[1], $true); Start-Sleep -Milliseconds 60
    foreach ($k in 1..12) { [PW72]::Mouse($h, 0x200, [int]($p[0] + ($p[2]-$p[0])*$k/12), [int]($p[1] + ($p[3]-$p[1])*$k/12), $true); Start-Sleep -Milliseconds 20 }
    Start-Sleep -Milliseconds 120; [PW72]::Mouse($h, 0x202, $p[2], $p[3], $false); 'pdragxy ok' }
  'pclick' { $h = Win; $s = Scale; $x = [int]([double]$A[0]*$s); $y = [int]([double]$A[1]*$s)
    [PW72]::Mouse($h, 0x200, $x, $y, $false); Start-Sleep -Milliseconds 100; [PW72]::Mouse($h, 0x201, $x, $y, $true); Start-Sleep -Milliseconds 60; [PW72]::Mouse($h, 0x202, $x, $y, $false); 'pclick ok' }
  'pwheel' { $h = Win; $s = Scale; $o = ClientOrigin; $x = [int]($o.X + [double]$A[0]*$s); $y = [int]($o.Y + [double]$A[1]*$s); $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { $d = if ($n -ge 0) { 120 } else { -120 }; [void][PW72]::PostMessage($h, 0x20A, [IntPtr](($d -band 0xFFFF) -shl 16), [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF))); Start-Sleep -Milliseconds 60 }; 'pwheel ok' }
  'ptype' { $h = Win; foreach ($ch in $A[0].ToCharArray()) { [void][PW72]::PostMessage($h, 0x102, [IntPtr][int]$ch, [IntPtr]1); Start-Sleep -Milliseconds 30 }; 'ptype ok' }
  'penter' { $h = Win; [void][PW72]::PostMessage($h, 0x100, [IntPtr]0x0D, [IntPtr]0x001C0001); Start-Sleep -Milliseconds 30; [void][PW72]::PostMessage($h, 0x101, [IntPtr]0x0D, [IntPtr]0xC01C0001); 'penter ok' }
  'pesc' { $h = Win; [void][PW72]::PostMessage($h, 0x100, [IntPtr]0x1B, [IntPtr]0x00010001); Start-Sleep -Milliseconds 30; [void][PW72]::PostMessage($h, 0x101, [IntPtr]0x1B, [IntPtr]0xC0010001); 'pesc ok' }
  'pshot' { # captura con PrintWindow (contenido de NUESTRA ventana aunque otra la tape)
    $h = Win; $r = New-Object Q72+RECT; [void][Q72]::GetClientRect($h, [ref]$r)
    $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
    $ok = [PW72]::PrintWindow($h, $dc, 3); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($A[0], [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$($A[0]) printwindow=$ok" }
  'key' { KeyCombo $A[0] }
  'type' { foreach ($ch in $A[0].ToCharArray()) { $k = [string]$ch; if ($k -eq ' ') { $k = 'space' }; KeyCombo $k } }
  'move' { MoveTo ([double]$A[0]) ([double]$A[1]) }
  'click' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; Strict; [Q72]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q72]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'wheel' { # wheel x y n : n muescas (positivo = arriba) sobre (x,y)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { Strict; [Q72]::mouse_event(0x800,0,0,$(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }),[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; foreach ($k in 1..2) { Strict; [Q72]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Q72]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'rclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; Strict; [Q72]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q72]::mouse_event(16,0,0,0,[UIntPtr]::Zero) }
  'down' { [void](Guard); Strict; [Q72]::mouse_event(2,0,0,0,[UIntPtr]::Zero) }
  'up' { [Q72]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'drag' { # drag x0 y0 x1 y1 [png]: pulsa, mueve en pasos, captura A[4] a mitad, suelta
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; Strict; [Q72]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4) { Shot $A[4] }; [Q72]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'sdrag' { # igual que drag pero con Mayus mantenida al soltar (S124: rutas absolutas)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; Strict; [Q72]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; [Q72]::Sc(0x2A, $false); Start-Sleep -Milliseconds 150; if ($A.Count -gt 4) { Shot $A[4] }; [Q72]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 200; [Q72]::Sc(0x2A, $true) }
  'extdrag' { # extdrag <rutas Windows separadas por ;> <srcX> <srcY> <x> <y> [shift] [png] : fuente OLE REAL (ventana propia naranja, DoDragDrop con CF_HDROP) -> (x,y) cliente de la app
    $src = "$env:TEMP\agm-d72run-dragsrc.ps1"
    Set-Content $src -Encoding UTF8 -Value @'
param([string]$Paths, [int]$X, [int]$Y)
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.Location = New-Object Drawing.Point($X, $Y); $f.Size = New-Object Drawing.Size(220, 70); $f.TopMost = $true; $f.ShowInTaskbar = $false
$l = New-Object System.Windows.Forms.Label; $l.Dock = 'Fill'; $l.Text = 'ARRASTRAR'; $l.BackColor = [Drawing.Color]::Orange; $l.TextAlign = 'MiddleCenter'
$l.Add_MouseDown({
  $c = New-Object System.Collections.Specialized.StringCollection
  foreach ($p in ($Paths -split ';')) { [void]$c.Add($p) }
  $d = New-Object System.Windows.Forms.DataObject; $d.SetFileDropList($c)
  [void]$l.DoDragDrop($d, [System.Windows.Forms.DragDropEffects]::Copy -bor [System.Windows.Forms.DragDropEffects]::Move)
})
$f.Controls.Add($l)
[System.Windows.Forms.Application]::Run($f)
'@
    [void](Guard); $sx = [int]$A[1]; $sy = [int]$A[2]; $shift = ($A.Count -gt 5 -and $A[5] -eq 'shift')
    $dp = Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @('-STA','-NoProfile','-ExecutionPolicy','Bypass','-File',$src,'-Paths',('"'+$A[0]+'"'),'-X',$sx,'-Y',$sy) -PassThru
    Start-Sleep -Milliseconds 2500
    try {
      [void](Guard)  # la fuente (TopMost) debe cubrir SOLO la propia app: sx,sy dentro de la ventana de prueba
      [void][Q72]::SetCursorPos($sx + 110, $sy + 35); Start-Sleep -Milliseconds 300; Strict; [Q72]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 250
      $h = Win; $s = Scale; $o = ClientOrigin; $tx = $o.X + [double]$A[3]*$s; $ty = $o.Y + [double]$A[4]*$s
      foreach ($k in 1..14) { [void][Q72]::SetCursorPos([int](($sx+110) + ($tx-($sx+110))*$k/14), [int](($sy+35) + ($ty-($sy+35))*$k/14)); Start-Sleep -Milliseconds 70 }
      Start-Sleep -Milliseconds 400
      if ($shift) { [Q72]::Sc(0x2A, $false); Start-Sleep -Milliseconds 150 }
      if ($A.Count -gt 6) { Shot $A[6] }
      [Q72]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 400
      if ($shift) { [Q72]::Sc(0x2A, $true) }
    } finally { Start-Sleep -Milliseconds 800; Stop-Process -Id $dp.Id -Force -ErrorAction SilentlyContinue; Remove-Item $src -ErrorAction SilentlyContinue } }
  'srclick' { # clic derecho con Mayus mantenida
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q72]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60; Strict; [Q72]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q72]::mouse_event(16,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [Q72]::Sc(0x2A, $true) }
  'mkfiles' { # largo.txt: 4000 líneas (una de cada 10 con 300 caracteres, para el ajuste); corto.txt: 10 líneas
    $root = 'C:\Users\angel\dev\agm-d72run\files'; Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory $root -Force | Out-Null
    $sb = New-Object System.Text.StringBuilder
    foreach ($i in 1..4000) { if ($i % 10 -eq 0) { [void]$sb.Append("linea $i " + ('palabra ' * 37) + "fin`n") } else { [void]$sb.Append("linea $i texto corto`n") } }
    [IO.File]::WriteAllText("$root\largo.txt", $sb.ToString()); [IO.File]::WriteAllText("$root\corto.txt", (1..10 | ForEach-Object { "corta $_" }) -join "`n")
    wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/agm-d72/files && cp /mnt/c/Users/angel/dev/agm-d72run/files/*.txt /tmp/agm-d72/files/' | Out-Null
    "ok $root y /tmp/agm-d72/files" }
  'col' { # col x y0 y1 : tramos de color (RGB hex) de la columna x del área cliente entre y0 e y1 (px lógicos)
    $h = Win; $s = Scale; $o = ClientOrigin; $x = [int]($o.X + [double]$A[0]*$s); $y0 = [int]($o.Y + [double]$A[1]*$s); $y1 = [int]($o.Y + [double]$A[2]*$s)
    $bmp = New-Object System.Drawing.Bitmap 1, ($y1-$y0+1); $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($x, $y0, 0, 0, $bmp.Size); $g.Dispose()
    $runs = @(); $prev = $null; $start = 0
    for ($i = 0; $i -le ($y1-$y0); $i++) { $c = $bmp.GetPixel(0, $i); $hx = '{0:X2}{1:X2}{2:X2}' -f $c.R, $c.G, $c.B
      if ($hx -ne $prev) { if ($prev) { $runs += ('{0}:{1}-{2}' -f $prev, [math]::Round($start/$s), [math]::Round(($i-1)/$s)) }; $prev = $hx; $start = $i } }
    $runs += ('{0}:{1}-{2}' -f $prev, [math]::Round($start/$s), [math]::Round(($y1-$y0)/$s)); $bmp.Dispose(); $runs -join ' ' }
  'fade' { # fade xin yin xout yout xs ys : entra, espera 0,6 s, sale y muestrea el color del pixel (xs,ys) a +0,2/0,6/0,9/1,3/2,0 s
    function Pix([double]$x, [double]$y) { $s = Scale; $o = ClientOrigin; $b = New-Object System.Drawing.Bitmap 1,1; $g = [System.Drawing.Graphics]::FromImage($b)
      $g.CopyFromScreen([int]($o.X + $x*$s), [int]($o.Y + $y*$s), 0, 0, $b.Size); $g.Dispose(); $c = $b.GetPixel(0,0); $b.Dispose(); '{0:X2}{1:X2}{2:X2}' -f $c.R,$c.G,$c.B }
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 50; MoveTo ([double]$A[0]+1) ([double]$A[1]); Start-Sleep -Milliseconds 600
    $out = @("dentro=" + (Pix $A[4] $A[5])); MoveTo ([double]$A[2]) ([double]$A[3]); $sw = [Diagnostics.Stopwatch]::StartNew()
    foreach ($t in 200,600,900,1300,2000) { while ($sw.ElapsedMilliseconds -lt $t) { Start-Sleep -Milliseconds 10 }; $out += ("+{0}ms={1}" -f $sw.ElapsedMilliseconds, (Pix $A[4] $A[5])) }
    $out -join ' ' }
  'rm' { wsl.exe -d Ubuntu -- bash -c 'rm -rf /tmp/agm-d72/files' | Out-Null; Remove-Item 'C:\Users\angel\dev\agm-d72run' -Recurse -Force -ErrorAction SilentlyContinue; Get-ChildItem $env:TEMP -Filter 'agm-d72run*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force; 'borrado' }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) }
}
