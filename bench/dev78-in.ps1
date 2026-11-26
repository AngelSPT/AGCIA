<#
 dev78-in.ps1 - Story 78 (derivado de dev76-in.ps1): lotes en el árbol (copiar/cortar/pegar/borrar N, menú, arrastre, terminal, OLE). Órdenes nuevas: mk | ls [ruta] | lock <ruta> | unlock. Antes: dev70-in.ps1 - Story 70 (derivado de dev69-in.ps1): entrada REAL (SendInput/SetCursorPos/mouse_event) sobre una instancia de agcia con estado y socket propios
 para verificar la barra del editor/visor, manual, uso de IA y Panel (FR-53, S141). Uso: dev70-in.ps1 -Cmd <orden> -A 'arg1|arg2|...'.
 Órdenes nuevas (76): mkimg (copia las muestras de /tmp/agm-d78/files de WSL a C:\Users\angel\dev\agm-d78-files) | mem (memoria del proceso) | pix x y (color de un píxel) | col <x> <y0> <y1> | rm.
 Coordenadas x,y en px LÓGICOS del área cliente. Antes de CADA inyección se exige que el primer plano sea la app; si no, se aborta.
 Estado: C:\Users\angel\dev\agm-d78-run, socket agm-d78-t. Aislamiento: LOCALAPPDATA/AGM_STATE_DIR de prueba.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })   # con -File los argumentos van en una sola cadena separada por |
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q78 {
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
[void][Q78]::SetProcessDPIAware()
$Dir = 'C:\Users\angel\dev\agm-d78-run'; $Sock = 'agm-d78-t'; $PidFile = "$Dir\pid.txt"
$CwdS = if ($env:DEV78_CWD) { $env:DEV78_CWD } else { 'C:\Users\angel\dev\agm-d78-files' }
$QCMD = if ($env:DEV78_CMD) { $env:DEV78_CMD } else { 'bash' }
$SC = @{ f2=0x3C; ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; backspace=0x0E; delete=0x53; tab=0x0F; space=0x39; enter=0x1C; left=0x4B; right=0x4D; home=0x47; end=0x4F; pageup=0x49; pagedown=0x51; up=0x48; down=0x50; '1'=2;'4'=5;'2'=3;'3'=4;'0'=0x0B;'-'=0x35;nadd=0x4E;nsub=0x4A;plus=0x1B
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard { $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }; $h }
function Scale { $h = Win; [Q78]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object Q78+POINT; [void][Q78]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { $h = Guard; $s = Scale; $o = ClientOrigin; [void][Q78]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)) }
# Story 76: hay otras instancias de prueba en la máquina; justo antes de CADA pulsación/rueda se exige que el primer plano
# sea la app y que la ventana bajo el puntero sea de su proceso (si no, se aborta sin pulsar).
function Chk { $h = Win; $p = New-Object Q78+POINT; [void][Q78]::GetCursorPos([ref]$p); $w = [Q78]::GetAncestor([Q78]::WindowFromPoint($p), 2); $pp = 0; [void][Q78]::GetWindowThreadProcessId($w, [ref]$pp)
  if ([FG]::GetForegroundWindow() -ne $h -or $pp -ne (AppProc).Id) { throw "ABORTA: primer plano/ventana bajo el puntero no es la app (pid $pp)" } }
function ME([uint32]$f, [uint32]$d = 0) { if ($f -ne 4 -and $f -ne 16) { Chk }; [Q78]::mouse_event($f,0,0,$d,[UIntPtr]::Zero) }
function KeyCombo([string]$combo) {
  $keys = $combo.ToLower().Split('+'); $codes = $keys | ForEach-Object { if (-not $SC.ContainsKey($_)) { throw "tecla desconocida $_" }; [uint16]$SC[$_] }
  [void](Guard); if ([FG]::GetForegroundWindow() -ne (Win)) { throw 'ABORTA: primer plano' }
  foreach ($c in $codes) { [Q78]::Sc($c, $false); Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($codes); foreach ($c in $codes) { [Q78]::Sc($c, $true); Start-Sleep -Milliseconds 25 }
}
function Shot([string]$out) {
  $h = Win; $r = New-Object Q78+RECT; [void][Q78]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($o.X, $o.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class IdlQ78 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double Sec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class CurQ78 {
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
function WRect { $h = Win; $r = New-Object Q78+RECT; [void][Q78]::GetWindowRect($h, [ref]$r); $c = New-Object Q78+RECT; [void][Q78]::GetClientRect($h, [ref]$c); "ventana ($($r.l),$($r.t)) $($r.r-$r.l)x$($r.b-$r.t) fisicos; cliente $($c.r)x$($c.b); zoomed=$([Q78]::IsZoomed($h)) escala=$(Scale)" }
switch ($Cmd) {
  'wrect' { WRect }
  'winsize' { # winsize w h : tamano de CLIENTE en px logicos
    $h = Win; [void][Q78]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300; $r = New-Object Q78+RECT; [void][Q78]::GetWindowRect($h, [ref]$r); $c = New-Object Q78+RECT; [void][Q78]::GetClientRect($h, [ref]$c)
    $dx = ($r.r-$r.l) - $c.r; $dy = ($r.b-$r.t) - $c.b; $s = Scale
    [void][Q78]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, [int]([double]$A[0]*$s)+$dx, [int]([double]$A[1]*$s)+$dy, 4); Start-Sleep -Milliseconds 800; WRect }
  'winpos' { $h = Win; $r = New-Object Q78+RECT; [void][Q78]::GetWindowRect($h, [ref]$r); [void][Q78]::SetWindowPos($h, [IntPtr]::Zero, [int]$A[0], [int]$A[1], $r.r-$r.l, $r.b-$r.t, 4); Start-Sleep -Milliseconds 400; WRect }
  'max' { [void][Q78]::ShowWindow((Win), 3); Start-Sleep -Milliseconds 900; WRect }
  'restore' { [void][Q78]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 900; WRect }
  'probe' { # probe x|y|nombre... (varios separados por ;) : mueve, esperza y lee el cursor del sistema
    foreach ($spec in ($A -join '|' -split ';')) { $q = $spec -split '\|'; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 500; MoveTo ([double]$q[0]+1) ([double]$q[1]); Start-Sleep -Milliseconds 400; "$($q[2]) ($($q[0]),$($q[1])): $([CurQ78]::Name())" } }
  'cursor' { Start-Sleep -Milliseconds 250; "cursor=" + [CurQ78]::Name() }
  'idle' { "idle {0:N0} s; LogonUI={1}" -f [IdlQ78]::Sec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L agm-d78-t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "cmd = `"$QCMD`"`ncwd = '$CwdS'`nsocket = `"$Sock`"`n" -Encoding ASCII
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_HELPER_BIN = '/tmp/agm-d78/agm-helper'; if ($env:DEV78_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV78_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    # sin argumentos de CLI la app PERSISTE su estado (con --cwd/--session no lo hace): `start <exe> persist` usa solo config.toml
    $argl = if ($A.Count -gt 1 -and $A[1] -eq 'persist') { @() } else { @('--cmd',$QCMD,'--cwd',$CwdS,'--socket',$Sock,'--session','agm-d78-t-0') }
    $p = if ($argl.Count) { Start-Process -FilePath $A[0] -ArgumentList $argl -PassThru } else { Start-Process -FilePath $A[0] -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'kill' { # mata SOLO la app (no tmux): simula cerrar la ventana
    Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1; 'app cerrada (tmux intacto)' }
  'restart' { # reabre la app con el estado existente (sin borrar nada); A[0] = exe
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; $env:AGM_HELPER_BIN = '/tmp/agm-d78/agm-helper'; if ($env:DEV78_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV78_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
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
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]; [Q78]::Sc(0x1D, $false); Start-Sleep -Milliseconds 60
    foreach ($k in 1..[math]::Abs($n)) { ME 0x800 $(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }); Start-Sleep -Milliseconds 60 }
    [Q78]::Sc(0x1D, $true) }
  'hwheel' { # hwheel x y n : rueda con Mayus
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]; [Q78]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60
    foreach ($k in 1..[math]::Abs($n)) { ME 0x800 $(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }); Start-Sleep -Milliseconds 60 }
    [Q78]::Sc(0x2A, $true) }
  'mods' { # mods <ctrl|shift|ctrl+shift> x y : clic con las modificadoras mantenidas (Ctrl+clic, Mayus+clic, Ctrl+Mayus+clic)
    MoveTo ([double]$A[1]) ([double]$A[2]); Start-Sleep -Milliseconds 150; $ks = $A[0].ToLower().Split('+') | ForEach-Object { [uint16]$SC[$_] }
    foreach ($k in $ks) { [void](Guard); [Q78]::Sc($k, $false); Start-Sleep -Milliseconds 60 }
    try { ME 2; Start-Sleep -Milliseconds 80; ME 4; Start-Sleep -Milliseconds 100 } finally { foreach ($k in $ks) { [Q78]::Sc($k, $true); Start-Sleep -Milliseconds 40 } } }
  'modsdbl' { # modsdbl <mods> x y : doble clic con modificadoras (debe ignorarse)
    MoveTo ([double]$A[1]) ([double]$A[2]); Start-Sleep -Milliseconds 150; $ks = $A[0].ToLower().Split('+') | ForEach-Object { [uint16]$SC[$_] }
    foreach ($k in $ks) { [void](Guard); [Q78]::Sc($k, $false); Start-Sleep -Milliseconds 60 }
    try { foreach ($i in 1..2) { ME 2; Start-Sleep -Milliseconds 40; ME 4; Start-Sleep -Milliseconds 60 } } finally { foreach ($k in $ks) { [Q78]::Sc($k, $true); Start-Sleep -Milliseconds 40 } } }
  'modsdrag' { # modsdrag <mods> x y dx dy : arrastre corto con modificadoras (R42: un arrastre no debe cambiar la seleccion)
    MoveTo ([double]$A[1]) ([double]$A[2]); Start-Sleep -Milliseconds 150; $ks = $A[0].ToLower().Split('+') | ForEach-Object { [uint16]$SC[$_] }
    foreach ($k in $ks) { [void](Guard); [Q78]::Sc($k, $false); Start-Sleep -Milliseconds 60 }
    try { ME 2; Start-Sleep -Milliseconds 100; foreach ($i in 1..8) { MoveTo ([double]$A[1]+[double]$A[3]*$i/8) ([double]$A[2]+[double]$A[4]*$i/8); Start-Sleep -Milliseconds 40 }; ME 4; Start-Sleep -Milliseconds 100 } finally { foreach ($k in $ks) { [Q78]::Sc($k, $true); Start-Sleep -Milliseconds 40 } } }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; foreach ($k in 1..2) { ME 2; Start-Sleep -Milliseconds 40; ME 4; Start-Sleep -Milliseconds 60 } }
  'rclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; ME 8; Start-Sleep -Milliseconds 80; ME 16 }
  'down' { [void](Guard); ME 2 }
  'up' { ME 4 }
  'drag' { # drag x0 y0 x1 y1 [png]: pulsa, mueve en pasos, captura A[4] a mitad, suelta
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; ME 2; Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4) { Shot $A[4] }; ME 4 }
  'sdrag' { # igual que drag pero con Mayus mantenida al soltar (S124: rutas absolutas)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; ME 2; Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; [Q78]::Sc(0x2A, $false); Start-Sleep -Milliseconds 150; if ($A.Count -gt 4) { Shot $A[4] }; ME 4; Start-Sleep -Milliseconds 200; [Q78]::Sc(0x2A, $true) }
  'cdrag' { # igual que drag pero con Ctrl mantenida al soltar (copiar)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; ME 2; Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; [Q78]::Sc(0x1D, $false); Start-Sleep -Milliseconds 150; if ($A.Count -gt 4) { Shot $A[4] }; ME 4; Start-Sleep -Milliseconds 200; [Q78]::Sc(0x1D, $true) }
  'extdrag' { # extdrag <rutas Windows separadas por ;> <srcX> <srcY> <x> <y> [shift] [png] : fuente OLE REAL (ventana propia naranja, DoDragDrop con CF_HDROP) -> (x,y) cliente de la app
    $src = "$env:TEMP\agm-d78-dragsrc.ps1"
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
      [void][Q78]::SetCursorPos($sx + 110, $sy + 35); Start-Sleep -Milliseconds 300; ME 2; Start-Sleep -Milliseconds 250
      $h = Win; $s = Scale; $o = ClientOrigin; $tx = $o.X + [double]$A[3]*$s; $ty = $o.Y + [double]$A[4]*$s
      foreach ($k in 1..14) { [void][Q78]::SetCursorPos([int](($sx+110) + ($tx-($sx+110))*$k/14), [int](($sy+35) + ($ty-($sy+35))*$k/14)); Start-Sleep -Milliseconds 70 }
      Start-Sleep -Milliseconds 400
      if ($shift) { [Q78]::Sc(0x2A, $false); Start-Sleep -Milliseconds 150 }
      if ($A.Count -gt 6) { Shot $A[6] }
      ME 4; Start-Sleep -Milliseconds 400
      if ($shift) { [Q78]::Sc(0x2A, $true) }
    } finally { Start-Sleep -Milliseconds 800; Stop-Process -Id $dp.Id -Force -ErrorAction SilentlyContinue; Remove-Item $src -ErrorAction SilentlyContinue } }
  'srclick' { # clic derecho con Mayus mantenida
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q78]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60; ME 8; Start-Sleep -Milliseconds 80; ME 16; Start-Sleep -Milliseconds 60; [Q78]::Sc(0x2A, $true) }
  'mk' { # mk : crea la carpeta de pruebas agm-d78-files (archivos con contenido distinto, carpeta destino y carpeta con hijo)
    $root = 'C:\Users\angel\dev\agm-d78-files'; Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory $root -Force | Out-Null
    foreach ($n in 'a','b','c','d','e','f') { Set-Content "$root\agm-d78-$n.txt" "contenido $n $(Get-Random)" -Encoding ASCII }
    New-Item -ItemType Directory "$root\agm-d78-dest","$root\agm-d78-src","$root\agm-d78-other" -Force | Out-Null; Set-Content "$root\agm-d78-src\hijo.txt" 'hijo' -Encoding ASCII
    'creado' }
  'ls' { # ls [ruta] : lista recursiva con hash corto
    $r = if ($A.Count) { $A[0] } else { 'C:\Users\angel\dev\agm-d78-files' }; Get-ChildItem $r -Recurse -Force | ForEach-Object { $rel = $_.FullName.Substring($r.Length); if ($_.PSIsContainer) { "$rel\" } else { "$rel " + (Get-FileHash $_.FullName -Algorithm MD5).Hash.Substring(0,6) } } }
  'lock' { # lock <ruta> : abre el archivo SIN compartir (otro proceso) hasta 'unlock'
    $f = $A[0]; $s = "$env:TEMP\agm-d78-lock.ps1"; Set-Content $s "`$fs = [IO.File]::Open('$f','Open','ReadWrite','None'); Start-Sleep 600" -Encoding ASCII
    $p = Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @('-NoProfile','-File',$s) -PassThru; $p.Id | Set-Content "$Dir\lockpid.txt"; Start-Sleep -Milliseconds 1500; 'bloqueado' }
  'exopen' { # exopen : crea agm-d78-ex, la abre en UNA ventana propia del Explorador (siempre encima) a la derecha de la app y muestra su HWND/rect
    $d = 'C:\Users\angel\dev\agm-d78-ex'; Remove-Item $d -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory $d -Force | Out-Null
    Start-Process explorer.exe -ArgumentList $d; Start-Sleep -Seconds 3
    $sh = New-Object -ComObject Shell.Application; $w = @($sh.Windows() | Where-Object { $_.LocationURL -like '*agm-d78-ex*' })
    if ($w.Count -ne 1) { throw "ventanas del Explorador de la carpeta propia: $($w.Count)" }
    $h = [IntPtr]$w[0].HWND; $o = ClientOrigin
    [void][Q78]::SetWindowPos($h, [IntPtr](-1), 1300, 250, 450, 400, 0x40); Start-Sleep -Milliseconds 800
    $r = New-Object Q78+RECT; [void][Q78]::GetWindowRect($h, [ref]$r); "hwnd=$($h.ToInt64()) rect=$($r.l),$($r.t),$($r.r),$($r.b)" }
  'exclose' { $sh = New-Object -ComObject Shell.Application; @($sh.Windows() | Where-Object { $_.LocationURL -like '*agm-d78-ex*' }) | ForEach-Object { $_.Quit() }; Start-Sleep -Milliseconds 800; 'explorador propio cerrado' }
  'exls' { $r = 'C:\Users\angel\dev\agm-d78-ex'; Get-ChildItem $r -Recurse -Force | ForEach-Object { $rel = $_.FullName.Substring($r.Length); if ($_.PSIsContainer) { "$rel\" } else { "$rel " + (Get-FileHash $_.FullName -Algorithm MD5).Hash.Substring(0,6) } } }
  'oledrag' { # oledrag x0 y0 sx sy : pulsa en (x0,y0) cliente de la app y arrastra hasta (sx,sy) de PANTALLA; solo suelta si bajo el puntero esta la ventana del Explorador propio (titulo agm-d78-ex); si no, Esc y aborta
    Add-Type -Namespace W78 -Name T -MemberDefinition '[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);'
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 300; ME 2; Start-Sleep -Milliseconds 200
    $c = New-Object Q78+POINT; [void][Q78]::GetCursorPos([ref]$c); $tx = [int]$A[2]; $ty = [int]$A[3]
    foreach ($k in 1..24) { [void][Q78]::SetCursorPos([int]($c.X + ($tx-$c.X)*$k/24), [int]($c.Y + ($ty-$c.Y)*$k/24)); Start-Sleep -Milliseconds 70 }
    Start-Sleep -Milliseconds 600
    $p = New-Object Q78+POINT; [void][Q78]::GetCursorPos([ref]$p); $w = [Q78]::GetAncestor([Q78]::WindowFromPoint($p), 2); $sb = New-Object System.Text.StringBuilder 256; [void][W78.T]::GetWindowText($w, $sb, 256)
    if ($sb.ToString() -notlike '*agm-d78-ex*') { [Q78]::Sc(0x01, $false); Start-Sleep -Milliseconds 100; [Q78]::Sc(0x01, $true); Start-Sleep -Milliseconds 200; ME 4; throw "ABORTA: bajo el puntero '$($sb.ToString())' no es el Explorador propio" }
    ME 4; Start-Sleep -Seconds 2; 'soltado' }
  'unlock' { try { Stop-Process -Id ([int](Get-Content "$Dir\lockpid.txt")) -Force -ErrorAction SilentlyContinue } catch {}; Remove-Item "$env:TEMP\agm-d78-lock.ps1" -ErrorAction SilentlyContinue; 'desbloqueado' }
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
  'fade' { # fade xin yin xout yout xs ys : entra, espera 0,6 s, sale y muestrea el color del pixel (xs,ys) a +0,2/0,6/0,9/1,3/2,0 s
    function Pix([double]$x, [double]$y) { $s = Scale; $o = ClientOrigin; $b = New-Object System.Drawing.Bitmap 1,1; $g = [System.Drawing.Graphics]::FromImage($b)
      $g.CopyFromScreen([int]($o.X + $x*$s), [int]($o.Y + $y*$s), 0, 0, $b.Size); $g.Dispose(); $c = $b.GetPixel(0,0); $b.Dispose(); '{0:X2}{1:X2}{2:X2}' -f $c.R,$c.G,$c.B }
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 50; MoveTo ([double]$A[0]+1) ([double]$A[1]); Start-Sleep -Milliseconds 600
    $out = @("dentro=" + (Pix $A[4] $A[5])); MoveTo ([double]$A[2]) ([double]$A[3]); $sw = [Diagnostics.Stopwatch]::StartNew()
    foreach ($t in 200,600,900,1300,2000) { while ($sw.ElapsedMilliseconds -lt $t) { Start-Sleep -Milliseconds 10 }; $out += ("+{0}ms={1}" -f $sw.ElapsedMilliseconds, (Pix $A[4] $A[5])) }
    $out -join ' ' }
  'rm' { try { Stop-Process -Id ([int](Get-Content "$Dir\lockpid.txt")) -Force -ErrorAction SilentlyContinue } catch {}; Remove-Item 'C:\Users\angel\dev\agm-d78-files','C:\Users\angel\dev\agm-d78-run','C:\Users\angel\dev\agm-d78-ex' -Recurse -Force -ErrorAction SilentlyContinue; Get-ChildItem $env:TEMP -Filter 'agm-d78*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force; 'borrado' }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) }
}
