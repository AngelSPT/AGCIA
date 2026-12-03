<#
 qa154-in.ps1 - Dev 146 (derivado de qa130-in.ps1; añade teclas 5-9, slash, backslash para teclado es-419): entrada REAL (SendInput/SetCursorPos/mouse_event) sobre una instancia de agcia con estado y socket propios.
 Uso: qa154-in.ps1 -Cmd <orden> -A 'arg1|arg2|...'.  Subórdenes:  start <exe> | shot <png> | key <teclas> | type <texto> | click <x> <y> | move <x> <y> | down | up | stop | find <png> <hex> | info
 Coordenadas x,y en px LÓGICOS del área cliente (origen arriba-izquierda de la ventana de la app). Antes de CADA inyección se exige
 que el primer plano sea la app; si no, se aborta (no se toca otra ventana). Estado: C:\Users\angel\dev\agm-qa154-run, socket qa154t.
 Teclas: 'ctrl+shift+w', 'esc', 'tab', 'space', 'enter', letras. Aislamiento: LOCALAPPDATA/AGM_STATE_DIR de prueba.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })   # con -File los argumentos van en una sola cadena separada por |
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class DEVQ144 {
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
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  public static void Sc(ushort sc, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = 8u | (up ? 2u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
}
'@
[void][DEVQ144]::SetProcessDPIAware()
$Dir = 'C:\Users\angel\dev\agm-qa154-run'; $Sock = 'qa154t'; $PidFile = "$Dir\pid.txt"
$QCMD = if ($env:DEV58_CMD) { $env:DEV58_CMD } else { 'bash' }
$SC = @{ ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; f2=0x3C; f1=0x3B; f3=0x3D; quote=0x28; acute=0x1A;  backspace=0x0E; delete=0x53; tab=0x0F; space=0x39; enter=0x1C; left=0x4B; right=0x4D; home=0x47; end=0x4F; pageup=0x49; pagedown=0x51; up=0x48; down=0x50; '1'=2;'4'=5;'2'=3;'3'=4;'0'=0x0B;'-'=0x35;'5'=6;'6'=7;'7'=8;'8'=9;'9'=0x0A;slash=0x35;apos=0x0C;lt=0x56;backslash=0x2B;'='=0x0D;plus=0x1B
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard { $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }; $h }
function Scale { $h = Win; [DEVQ144]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object DEVQ144+POINT; [void][DEVQ144]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { $h = Guard; $s = Scale; $o = ClientOrigin; [void][DEVQ144]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)) }
# AltGr real = Ctrl izq + Alt der (extendida); uni = texto por KEYEVENTF_UNICODE (VK_PACKET, como un IME)
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class XX123 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  public static void Raw(ushort sc, ushort vk, uint fl) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.vk = vk; i[0].ki.fl = fl; SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static void Uni(char c) { Raw((ushort)c, 0, 4); Raw((ushort)c, 0, 4 | 2); }
}
'@
function AltGr([string]$key) { [void](Guard)
  [XX123]::Raw(0x1D,0,8); [XX123]::Raw(0x38,0,8 -bor 1); Start-Sleep -Milliseconds 40
  [XX123]::Raw([uint16]$SC[$key],0,8); Start-Sleep -Milliseconds 30; [XX123]::Raw([uint16]$SC[$key],0,8 -bor 2); Start-Sleep -Milliseconds 40
  [XX123]::Raw(0x38,0,8 -bor 1 -bor 2); [XX123]::Raw(0x1D,0,8 -bor 2) }
function Uni([string]$t) { [void](Guard); foreach ($ch in $t.ToCharArray()) { [XX123]::Uni($ch); Start-Sleep -Milliseconds 30 } }
function KeyCombo([string]$combo) {
  $keys = $combo.ToLower().Split('+'); $codes = $keys | ForEach-Object { if (-not $SC.ContainsKey($_)) { throw "tecla desconocida $_" }; [uint16]$SC[$_] }
  [void](Guard)
  # teclas EXTENDIDAS (flechas, Inicio/Fin, RePag/AvPag, Supr, Ins): sin KEYEVENTF_EXTENDEDKEY el scancode es el del teclado numerico
  $ext = @(0x4B,0x4D,0x48,0x50,0x47,0x4F,0x49,0x51,0x53,0x52)
  foreach ($c in $codes) { if ($ext -contains $c) { [XX123]::Raw($c,0,8 -bor 1) } else { [DEVQ144]::Sc($c, $false) }; Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($codes); foreach ($c in $codes) { if ($ext -contains $c) { [XX123]::Raw($c,0,8 -bor 1 -bor 2) } else { [DEVQ144]::Sc($c, $true) }; Start-Sleep -Milliseconds 25 }
}
function FgOk { if ([FG]::GetForegroundWindow() -ne (Win)) { throw 'ABORTA: la app perdio el primer plano antes del clic' } }
function PShot([string]$out) {
  $h = Win; $r = New-Object DEVQ144+RECT; [void][DEVQ144]::GetWindowRect($h, [ref]$r); $w = $r.r - $r.l; $hh = $r.b - $r.t
  $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [void][DEVQ144]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$out ${w}x$hh (PrintWindow)" }
function Shot([string]$out) {
  $h = Win; $r = New-Object DEVQ144+RECT; [void][DEVQ144]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($o.X, $o.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class IdlQA123 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double Sec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class CurDEVQ144 {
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
function WRect { $h = Win; $r = New-Object DEVQ144+RECT; [void][DEVQ144]::GetWindowRect($h, [ref]$r); $c = New-Object DEVQ144+RECT; [void][DEVQ144]::GetClientRect($h, [ref]$c); "ventana ($($r.l),$($r.t)) $($r.r-$r.l)x$($r.b-$r.t) fisicos; cliente $($c.r)x$($c.b); zoomed=$([DEVQ144]::IsZoomed($h)) escala=$(Scale)" }
switch ($Cmd) {
  'fg' { Set-AppForeground (Win); Start-Sleep -Milliseconds 400; "fg_ok=$([FG]::GetForegroundWindow() -eq (Win))" }
  'wrect' { WRect }
  'winsize' { # winsize w h : tamano de CLIENTE en px logicos
    $h = Win; [void][DEVQ144]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300; $r = New-Object DEVQ144+RECT; [void][DEVQ144]::GetWindowRect($h, [ref]$r); $c = New-Object DEVQ144+RECT; [void][DEVQ144]::GetClientRect($h, [ref]$c)
    $dx = ($r.r-$r.l) - $c.r; $dy = ($r.b-$r.t) - $c.b; $s = Scale
    [void][DEVQ144]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, [int]([double]$A[0]*$s)+$dx, [int]([double]$A[1]*$s)+$dy, 4); Start-Sleep -Milliseconds 800; WRect }
  'winpos' { $h = Win; $r = New-Object DEVQ144+RECT; [void][DEVQ144]::GetWindowRect($h, [ref]$r); [void][DEVQ144]::SetWindowPos($h, [IntPtr]::Zero, [int]$A[0], [int]$A[1], $r.r-$r.l, $r.b-$r.t, 4); Start-Sleep -Milliseconds 400; WRect }
  'max' { [void][DEVQ144]::ShowWindow((Win), 3); Start-Sleep -Milliseconds 900; WRect }
  'restore' { [void][DEVQ144]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 900; WRect }
  'probe' { # probe x|y|nombre... (varios separados por ;) : mueve, esperza y lee el cursor del sistema
    foreach ($spec in ($A -join '|' -split ';')) { $q = $spec -split '\|'; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 500; MoveTo ([double]$q[0]+1) ([double]$q[1]); Start-Sleep -Milliseconds 400; "$($q[2]) ($($q[0]),$($q[1])): $([CurDEVQ144]::Name())" } }
  'cursor' { Start-Sleep -Milliseconds 250; "cursor=" + [CurDEVQ144]::Name() }
  'idle' { "idle {0:N0} s; LogonUI={1}" -f [IdlQA123]::Sec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L qa154t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "# comentario del usuario: debe sobrevivir a los guardados`ncmd = `"$QCMD`" # shell`ncwd = '$($env:QA144_CWD)'`nsocket = `"$Sock`"`n$(if ($env:QA144_FONT) { "font_px = $($env:QA144_FONT)`n" })" -Encoding ASCII
    if ($env:QA154_THEME) { Add-Content "$Dir\state\config.toml" ("theme = ""{0}""" -f $env:QA154_THEME) -Encoding ASCII }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_TEST_HELPER_MISSING = '1'; if ($env:DEV58_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV58_SCRIPT; $env:AGM_TEST_STEP_MS = "$(if ($env:QA144_STEP) { $env:QA144_STEP } else { 1500 })" } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    # sin argumentos de CLI la app PERSISTE su estado (con --cwd/--session no lo hace): `start <exe> persist` usa solo config.toml
    $argl = if ($A.Count -gt 1 -and $A[1] -eq 'persist') { @() } else { @('--cmd',"`"$QCMD`"",'--cwd',$env:QA144_CWD,'--socket',$Sock,'--session','qa154t-0') }
    $p = if ($argl.Count) { Start-Process -FilePath $A[0] -ArgumentList $argl -PassThru } else { Start-Process -FilePath $A[0] -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'kill' { # mata SOLO la app (no tmux): simula cerrar la ventana
    Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1; 'app cerrada (tmux intacto)' }
  'restart' { # reabre la app con el estado existente (sin borrar nada); A[0] = exe
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_TEST_HELPER_MISSING = '1'; if ($env:DEV58_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV58_SCRIPT; $env:AGM_TEST_STEP_MS = "$(if ($env:QA144_STEP) { $env:QA144_STEP } else { 1500 })" } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    $p = Start-Process -FilePath $A[0] -PassThru; $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h; "app pid=$($p.Id)" }
  'shot' { [void](Guard); Shot $A[0] }
  'key' { KeyCombo $A[0] }
  'uni' { Uni $A[0] }
  'altgr' { AltGr $A[0] }
  'type' { foreach ($ch in $A[0].ToCharArray()) { $k = [string]$ch; if ($k -eq ' ') { $k = 'space' }; KeyCombo $k } }
  'move' { MoveTo ([double]$A[0]) ([double]$A[1]) }
  'pshot' { PShot $A[0] }
  'macro' { # macro key:ctrl+s|type:x|sleep:1200|pshot:C:\x.png ... : varias ordenes en UN proceso (menos ventana para que otro agente robe el foco)
    foreach ($m in $A) { $k, $v = $m -split ':', 2
      switch ($k) { 'fg' { Set-AppForeground (Win); Start-Sleep -Milliseconds 400 } 'key' { KeyCombo $v } 'cclick' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; [DEVQ144]::Sc(0x1D, $false); Start-Sleep -Milliseconds 60; [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [DEVQ144]::Sc(0x1D, $true) } 'asdrag' { $q = $v -split ','; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 150; FgOk; [DEVQ144]::Sc(0x38, $false); [DEVQ144]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60; [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100; foreach ($k in 1..10) { MoveTo ([double]$q[0] + ([double]$q[2]-[double]$q[0])*$k/10) ([double]$q[1] + ([double]$q[3]-[double]$q[1])*$k/10); Start-Sleep -Milliseconds 40 }; Start-Sleep -Milliseconds 200; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [DEVQ144]::Sc(0x2A, $true); [DEVQ144]::Sc(0x38, $true) } 'dclick2' { $q = $v -split ','; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 150; FgOk; foreach ($n in 1..2) { [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds ([int]$q[2]); [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds ([int]$q[3]) } } 'uni' { Uni $v } 'altgr' { AltGr $v } 'rclick' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; [DEVQ144]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [DEVQ144]::mouse_event(16,0,0,0,[UIntPtr]::Zero) } 'type' { foreach ($ch in $v.ToCharArray()) { $q = [string]$ch; if ($q -eq ' ') { $q = 'space' }; KeyCombo $q } } 'sleep' { Start-Sleep -Milliseconds ([int]$v) } 'pshot' { PShot $v } 'click' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero) } 'mclick' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; [DEVQ144]::mouse_event(0x20,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [DEVQ144]::mouse_event(0x40,0,0,0,[UIntPtr]::Zero) } 'dclick' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; foreach ($n in 1..2) { [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } } } } }
  'click' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; FgOk; [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'wheel' { # wheel x y n : n muescas (positivo = arriba) sobre (x,y)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { [DEVQ144]::mouse_event(0x800,0,0,$(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }),[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'shiftwheel' { # shiftwheel x y n : como wheel pero con Mayus pulsada (scancode, primer plano comprobado)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [void](Guard); [DEVQ144]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60; $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { [DEVQ144]::mouse_event(0x800,0,0,$(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }),[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
    [DEVQ144]::Sc(0x2A, $true) }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; FgOk; foreach ($k in 1..2) { [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'rclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [DEVQ144]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [DEVQ144]::mouse_event(16,0,0,0,[UIntPtr]::Zero) }
  'down' { [void](Guard); [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero) }
  'up' { [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'drag' { # drag x0 y0 x1 y1 [png]: pulsa, mueve en pasos, captura A[4] a mitad, suelta
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; [DEVQ144]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4) { Shot $A[4] }; [DEVQ144]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'cfg' { Get-Content "$Dir\state\config.toml" -Raw }
  'clean' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; 'limpio' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) }
}
