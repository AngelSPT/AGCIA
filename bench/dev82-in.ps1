<#
 dev82-in.ps1 - Story 82 (derivado de dev78-in.ps1): entrada REAL (SendInput/mouse_event) sobre una instancia de agcia con estado y socket propios para verificar Ctrl+clic de enlaces.
 Uso: dev82-in.ps1 -Cmd <orden> -A 'arg1|arg2|...'. Coordenadas x,y en px LOGICOS del area cliente. Antes de CADA inyeccion se exige que el primer plano sea la app y la ventana bajo el puntero.
 Ordenes nuevas: hover x y [png] [png2] | ctrlhold | ctrlrelease | ctrlclick x y | cdragsel x0 y0 x1 y1.
 Estado: C:\Users\angel\dev\agm-d82-run, socket agm-d82-t. Aislamiento: LOCALAPPDATA/AGM_STATE_DIR de prueba.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })   # con -File los argumentos van en una sola cadena separada por |
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q82 {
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
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  public static void Sc(ushort sc, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = 8u | (up ? 2u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
}
'@
[void][Q82]::SetProcessDPIAware()
$Dir = 'C:\Users\angel\dev\agm-d82-run'; $Sock = 'agm-d82-t'; $PidFile = "$Dir\pid.txt"
$CwdS = if ($env:DEV82_CWD) { $env:DEV82_CWD } else { 'C:\Users\angel\dev\agm-d82-files' }
$QCMD = if ($env:DEV82_CMD) { $env:DEV82_CMD } else { 'bash' }
$SC = @{ f2=0x3C; ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; backspace=0x0E; delete=0x53; tab=0x0F; space=0x39; enter=0x1C; left=0x4B; right=0x4D; home=0x47; end=0x4F; pageup=0x49; pagedown=0x51; up=0x48; down=0x50; '1'=2;'4'=5;'2'=3;'3'=4;'0'=0x0B;'-'=0x35;nadd=0x4E;nsub=0x4A;plus=0x1B
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard { $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }; $h }
function Scale { $h = Win; [Q82]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object Q82+POINT; [void][Q82]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { $h = Guard; $s = Scale; $o = ClientOrigin; [void][Q82]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)) }
# Story 76: hay otras instancias de prueba en la máquina; justo antes de CADA pulsación/rueda se exige que el primer plano
# sea la app y que la ventana bajo el puntero sea de su proceso (si no, se aborta sin pulsar).
function Chk { $h = Win; $p = New-Object Q82+POINT; [void][Q82]::GetCursorPos([ref]$p); $w = [Q82]::GetAncestor([Q82]::WindowFromPoint($p), 2); $pp = 0; [void][Q82]::GetWindowThreadProcessId($w, [ref]$pp)
  if ([FG]::GetForegroundWindow() -ne $h -or $pp -ne (AppProc).Id) { throw "ABORTA: primer plano/ventana bajo el puntero no es la app (pid $pp)" } }
function ME([uint32]$f, [uint32]$d = 0) { if ($f -ne 4 -and $f -ne 16) { Chk }; [Q82]::mouse_event($f,0,0,$d,[UIntPtr]::Zero) }
function KeyCombo([string]$combo) {
  $keys = $combo.ToLower().Split('+'); $codes = $keys | ForEach-Object { if (-not $SC.ContainsKey($_)) { throw "tecla desconocida $_" }; [uint16]$SC[$_] }
  [void](Guard); if ([FG]::GetForegroundWindow() -ne (Win)) { throw 'ABORTA: primer plano' }
  foreach ($c in $codes) { [Q82]::Sc($c, $false); Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($codes); foreach ($c in $codes) { [Q82]::Sc($c, $true); Start-Sleep -Milliseconds 25 }
}
function Shot([string]$out) {
  $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { throw 'ABORTA: la captura no se toma: la ventana de la app no esta en primer plano (se veria otra ventana)' } $r = New-Object Q82+RECT; [void][Q82]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($o.X, $o.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class IdlQ82 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double Sec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class CurQ82 {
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
function WRect { $h = Win; $r = New-Object Q82+RECT; [void][Q82]::GetWindowRect($h, [ref]$r); $c = New-Object Q82+RECT; [void][Q82]::GetClientRect($h, [ref]$c); "ventana ($($r.l),$($r.t)) $($r.r-$r.l)x$($r.b-$r.t) fisicos; cliente $($c.r)x$($c.b); zoomed=$([Q82]::IsZoomed($h)) escala=$(Scale)" }
switch ($Cmd) {
  'wrect' { WRect }
  'winsize' { # winsize w h : tamano de CLIENTE en px logicos
    $h = Win; [void][Q82]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300; $r = New-Object Q82+RECT; [void][Q82]::GetWindowRect($h, [ref]$r); $c = New-Object Q82+RECT; [void][Q82]::GetClientRect($h, [ref]$c)
    $dx = ($r.r-$r.l) - $c.r; $dy = ($r.b-$r.t) - $c.b; $s = Scale
    [void][Q82]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, [int]([double]$A[0]*$s)+$dx, [int]([double]$A[1]*$s)+$dy, 4); Start-Sleep -Milliseconds 800; WRect }
  'winpos' { $h = Win; $r = New-Object Q82+RECT; [void][Q82]::GetWindowRect($h, [ref]$r); [void][Q82]::SetWindowPos($h, [IntPtr]::Zero, [int]$A[0], [int]$A[1], $r.r-$r.l, $r.b-$r.t, 4); Start-Sleep -Milliseconds 400; WRect }
  'max' { [void][Q82]::ShowWindow((Win), 3); Start-Sleep -Milliseconds 900; WRect }
  'restore' { [void][Q82]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 900; WRect }
  'probe' { # probe x|y|nombre... (varios separados por ;) : mueve, esperza y lee el cursor del sistema
    foreach ($spec in ($A -join '|' -split ';')) { $q = $spec -split '\|'; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 500; MoveTo ([double]$q[0]+1) ([double]$q[1]); Start-Sleep -Milliseconds 400; "$($q[2]) ($($q[0]),$($q[1])): $([CurQ82]::Name())" } }
  'cursor' { Start-Sleep -Milliseconds 250; "cursor=" + [CurQ82]::Name() }
  'idle' { "idle {0:N0} s; LogonUI={1}" -f [IdlQ82]::Sec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L agm-d82-t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "cmd = `"$QCMD`"`ncwd = '$CwdS'`nsocket = `"$Sock`"`n" -Encoding ASCII
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_HELPER_BIN = '/tmp/agm-d82/agm-helper'; if ($env:DEV82_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV82_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    # sin argumentos de CLI la app PERSISTE su estado (con --cwd/--session no lo hace): `start <exe> persist` usa solo config.toml
    $argl = if ($A.Count -gt 1 -and $A[1] -eq 'persist') { @() } else { @('--cmd',$QCMD,'--cwd',$CwdS,'--socket',$Sock,'--session','agm-d82-t-0') }
    $p = if ($argl.Count) { Start-Process -FilePath $A[0] -ArgumentList $argl -PassThru } else { Start-Process -FilePath $A[0] -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'kill' { # mata SOLO la app (no tmux): simula cerrar la ventana
    Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1; 'app cerrada (tmux intacto)' }
  'restart' { # reabre la app con el estado existente (sin borrar nada); A[0] = exe
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_HELPER_BIN = '/tmp/agm-d82/agm-helper'; if ($env:DEV82_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV82_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    $p = Start-Process -FilePath $A[0] -PassThru; $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h; "app pid=$($p.Id)" }
  'shot' { [void](Guard); Shot $A[0] }
  'key' { KeyCombo $A[0] }
  'type' { foreach ($ch in $A[0].ToCharArray()) { $k = [string]$ch; if ($k -eq ' ') { $k = 'space' }; KeyCombo $k } }
  'move' { MoveTo ([double]$A[0]) ([double]$A[1]) }
  'click' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; ME 2; Start-Sleep -Milliseconds 80; ME 4 }
  'wheel' { # wheel x y n : n muescas (positivo = arriba) sobre (x,y)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { ME 0x800 $(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }); Start-Sleep -Milliseconds 60 } }
  'cwheel' { # cwheel x y n : Ctrl+rueda (n muescas, positivo = arriba)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]; [Q82]::Sc(0x1D, $false); Start-Sleep -Milliseconds 60
    foreach ($k in 1..[math]::Abs($n)) { ME 0x800 $(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }); Start-Sleep -Milliseconds 60 }
    [Q82]::Sc(0x1D, $true) }
  'hwheel' { # hwheel x y n : rueda con Mayus
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]; [Q82]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60
    foreach ($k in 1..[math]::Abs($n)) { ME 0x800 $(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }); Start-Sleep -Milliseconds 60 }
    [Q82]::Sc(0x2A, $true) }
  'mods' { # mods <ctrl|shift|ctrl+shift> x y : clic con las modificadoras mantenidas (Ctrl+clic, Mayus+clic, Ctrl+Mayus+clic)
    MoveTo ([double]$A[1]) ([double]$A[2]); Start-Sleep -Milliseconds 150; $ks = $A[0].ToLower().Split('+') | ForEach-Object { [uint16]$SC[$_] }
    foreach ($k in $ks) { [void](Guard); [Q82]::Sc($k, $false); Start-Sleep -Milliseconds 60 }
    try { ME 2; Start-Sleep -Milliseconds 80; ME 4; Start-Sleep -Milliseconds 100 } finally { foreach ($k in $ks) { [Q82]::Sc($k, $true); Start-Sleep -Milliseconds 40 } } }
  'modsdbl' { # modsdbl <mods> x y : doble clic con modificadoras (debe ignorarse)
    MoveTo ([double]$A[1]) ([double]$A[2]); Start-Sleep -Milliseconds 150; $ks = $A[0].ToLower().Split('+') | ForEach-Object { [uint16]$SC[$_] }
    foreach ($k in $ks) { [void](Guard); [Q82]::Sc($k, $false); Start-Sleep -Milliseconds 60 }
    try { foreach ($i in 1..2) { ME 2; Start-Sleep -Milliseconds 40; ME 4; Start-Sleep -Milliseconds 60 } } finally { foreach ($k in $ks) { [Q82]::Sc($k, $true); Start-Sleep -Milliseconds 40 } } }
  'modsdrag' { # modsdrag <mods> x y dx dy : arrastre corto con modificadoras (R42: un arrastre no debe cambiar la seleccion)
    MoveTo ([double]$A[1]) ([double]$A[2]); Start-Sleep -Milliseconds 150; $ks = $A[0].ToLower().Split('+') | ForEach-Object { [uint16]$SC[$_] }
    foreach ($k in $ks) { [void](Guard); [Q82]::Sc($k, $false); Start-Sleep -Milliseconds 60 }
    try { ME 2; Start-Sleep -Milliseconds 100; foreach ($i in 1..8) { MoveTo ([double]$A[1]+[double]$A[3]*$i/8) ([double]$A[2]+[double]$A[4]*$i/8); Start-Sleep -Milliseconds 40 }; ME 4; Start-Sleep -Milliseconds 100 } finally { foreach ($k in $ks) { [Q82]::Sc($k, $true); Start-Sleep -Milliseconds 40 } } }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; foreach ($k in 1..2) { ME 2; Start-Sleep -Milliseconds 40; ME 4; Start-Sleep -Milliseconds 60 } }
  'rclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; ME 8; Start-Sleep -Milliseconds 80; ME 16 }
  'down' { [void](Guard); ME 2 }
  'up' { ME 4 }
  'drag' { # drag x0 y0 x1 y1 [png]: pulsa, mueve en pasos, captura A[4] a mitad, suelta
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; ME 2; Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4) { Shot $A[4] }; ME 4 }
  'hover' { # hover x y [png] [png2] : Ctrl pulsado + mover a (x,y); informa cursor y captura; suelta Ctrl e informa cursor
    [void](Guard); MoveTo ([double]$A[0]-3) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q82]::Sc(0x1D, $false); Start-Sleep -Milliseconds 150
    try { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 120; MoveTo ([double]$A[0]+1) ([double]$A[1]); Start-Sleep -Milliseconds 700
      $c1 = [CurQ82]::Name(); if ($A.Count -gt 2) { Shot $A[2] | Out-Null } } finally { [Q82]::Sc(0x1D, $true) }
    Start-Sleep -Milliseconds 500; $c2 = [CurQ82]::Name(); if ($A.Count -gt 3) { Shot $A[3] | Out-Null }; "cursor con Ctrl=$c1 ; tras soltar Ctrl (sin mover)=$c2" }
  'stale' { # stale x y png1 png2 : Ctrl pulsado, hover (sin foco o con el), captura, la rejilla cambia (echo por el socket propio), captura, suelta Ctrl
    [void](Guard); MoveTo ([double]$A[0]-3) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q82]::Sc(0x1D, $false); Start-Sleep -Milliseconds 150
    try { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 120; MoveTo ([double]$A[0]+1) ([double]$A[1]); Start-Sleep -Milliseconds 700; Shot $A[2] | Out-Null
      wsl.exe -d Ubuntu -- tmux -L agm-d82-t send-keys -t agm-d82-t-0 'seq 1 60' Enter; Start-Sleep -Milliseconds 900; Shot $A[3] | Out-Null; "cursor tras el cambio=" + [CurQ82]::Name() } finally { [Q82]::Sc(0x1D, $true) } }
  'fastclick' { # fastclick x y : Ctrl+clic SIN espera previa ni entre down y up (veredicto de existencia aun sin cache => pending_open)
    MoveTo ([double]$A[0]-3) ([double]$A[1]); Start-Sleep -Milliseconds 150; [void](Guard); [Q82]::Sc(0x1D, $false); Start-Sleep -Milliseconds 120
    try { MoveTo ([double]$A[0]) ([double]$A[1]); ME 2; ME 4; Start-Sleep -Milliseconds 1500 } finally { [Q82]::Sc(0x1D, $true) } }
  'ctrlhold' { [void](Guard); [Q82]::Sc(0x1D, $false); 'ctrl abajo' }
  'ctrlrelease' { [Q82]::Sc(0x1D, $true); 'ctrl arriba' }
  'ctrlclick' { # ctrlclick x y : Ctrl+clic y libera siempre Ctrl
    MoveTo ([double]$A[0]-3) ([double]$A[1]); Start-Sleep -Milliseconds 150; [void](Guard); [Q82]::Sc(0x1D, $false); Start-Sleep -Milliseconds 150
    try { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 700; ME 2; Start-Sleep -Milliseconds 80; ME 4; Start-Sleep -Milliseconds 150 } finally { [Q82]::Sc(0x1D, $true) } }
  'cdragsel' { # cdragsel x0 y0 x1 y1 : Ctrl+arrastre
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [void](Guard); [Q82]::Sc(0x1D, $false); Start-Sleep -Milliseconds 100
    try { ME 2; Start-Sleep -Milliseconds 100; foreach ($k in 1..10) { MoveTo ([double]$A[0]+([double]$A[2]-[double]$A[0])*$k/10) ([double]$A[1]+([double]$A[3]-[double]$A[1])*$k/10); Start-Sleep -Milliseconds 40 }; ME 4; Start-Sleep -Milliseconds 150 } finally { [Q82]::Sc(0x1D, $true) } }
  'mem' { $p = AppProc; $p.Refresh(); "ws={0:N1} MB privado={1:N1} MB" -f ($p.WorkingSet64/1MB), ($p.PrivateMemorySize64/1MB) }
  'pix' { $s = Scale; $o = ClientOrigin; $b = New-Object System.Drawing.Bitmap 1,1; $g = [System.Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen([int]($o.X + [double]$A[0]*$s), [int]($o.Y + [double]$A[1]*$s), 0, 0, $b.Size); $g.Dispose(); $c = $b.GetPixel(0,0); $b.Dispose(); '{0:X2}{1:X2}{2:X2}' -f $c.R,$c.G,$c.B }
  'col' { # col x y0 y1 : tramos de color (RGB hex) de la columna x del área cliente entre y0 e y1 (px lógicos)
    $h = Win; $s = Scale; $o = ClientOrigin; $x = [int]($o.X + [double]$A[0]*$s); $y0 = [int]($o.Y + [double]$A[1]*$s); $y1 = [int]($o.Y + [double]$A[2]*$s)
    $bmp = New-Object System.Drawing.Bitmap 1, ($y1-$y0+1); $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($x, $y0, 0, 0, $bmp.Size); $g.Dispose()
    $runs = @(); $prev = $null; $start = 0
    for ($i = 0; $i -le ($y1-$y0); $i++) { $c = $bmp.GetPixel(0, $i); $hx = '{0:X2}{1:X2}{2:X2}' -f $c.R, $c.G, $c.B
      if ($hx -ne $prev) { if ($prev) { $runs += ('{0}:{1}-{2}' -f $prev, [math]::Round($start/$s), [math]::Round(($i-1)/$s)) }; $prev = $hx; $start = $i } }
    $runs += ('{0}:{1}-{2}' -f $prev, [math]::Round($start/$s), [math]::Round(($y1-$y0)/$s)); $bmp.Dispose(); $runs -join ' ' }
  'rm' { Remove-Item 'C:\Users\angel\dev\agm-d82-run' -Recurse -Force -ErrorAction SilentlyContinue; Get-ChildItem $env:TEMP -Filter 'agm-d82*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force; 'borrado' }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) }
}
