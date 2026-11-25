<#
 dev67-in.ps1 - Story 67 (derivado de qa62-in.ps1): entrada REAL (SendInput/SetCursorPos/mouse_event) sobre una instancia de agcia con estado y socket propios.
 Uso: in24.ps1 -Cmd <orden> -A 'arg1|arg2|...'.  Subórdenes:  start <exe> | shot <png> | key <teclas> | type <texto> | click <x> <y> | move <x> <y> | down | up | stop | find <png> <hex> | info
 Coordenadas x,y en px LÓGICOS del área cliente (origen arriba-izquierda de la ventana de la app). Antes de CADA inyección se exige
 que el primer plano sea la app; si no, se aborta (no se toca otra ventana). Estado: %TEMP%\agm-s67-run, socket s67t.
 Teclas: 'ctrl+shift+w', 'esc', 'tab', 'space', 'enter', letras. Aislamiento: LOCALAPPDATA/AGM_STATE_DIR de prueba.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })   # con -File los argumentos van en una sola cadena separada por |
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q67 {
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
[void][Q67]::SetProcessDPIAware()
$Dir = Join-Path $env:TEMP 'agm-s67-run'; $Sock = 's67t'; $PidFile = "$Dir\pid.txt"
$QCMD = if ($env:DEV58_CMD) { $env:DEV58_CMD } else { 'bash' }
$SC = @{ f1=0x3B; '\'=0x56; ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; backspace=0x0E; delete=0x53; tab=0x0F; space=0x39; enter=0x1C; left=0x4B; right=0x4D; home=0x47; end=0x4F; pageup=0x49; pagedown=0x51; up=0x48; down=0x50; '1'=2;'4'=5;'2'=3;'3'=4;'0'=0x0B;'-'=0x35
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W67 {
  [StructLayout(LayoutKind.Sequential)] public struct P { public int x, y; }
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out P p);
  public static uint PidUnderCursor() { P p; GetCursorPos(out p); IntPtr h = WindowFromPoint(p); if (h == IntPtr.Zero) return 0; IntPtr r = GetAncestor(h, 2); uint pid; GetWindowThreadProcessId(r == IntPtr.Zero ? h : r, out pid); return pid; }
}
'@
# Seguridad (story 67): antes de cada clic se exige que la ventana bajo el cursor sea la de la app (PID propio); si no, aborta.
function CurGuard { Start-Sleep -Milliseconds 20; $u = [W67]::PidUnderCursor(); if ([int]$u -ne [int](Get-Content $PidFile)) { [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero); throw "ABORTA: bajo el cursor hay una ventana ajena (pid=$u)" } }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard { $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }; $h }
function Scale { $h = Win; [Q67]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object Q67+POINT; [void][Q67]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { $h = Guard; $s = Scale; $o = ClientOrigin; [void][Q67]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)); CurGuard }
function KeyCombo([string]$combo) {
  $keys = $combo.ToLower().Split('+'); $codes = $keys | ForEach-Object { if (-not $SC.ContainsKey($_)) { throw "tecla desconocida $_" }; [uint16]$SC[$_] }
  [void](Guard)
  foreach ($c in $codes) { [Q67]::Sc($c, $false); Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($codes); foreach ($c in $codes) { [Q67]::Sc($c, $true); Start-Sleep -Milliseconds 25 }
}
function FgOk { if ([FG]::GetForegroundWindow() -ne (Win)) { throw 'ABORTA: la app perdio el primer plano antes del clic' } }
function PShot([string]$out) {
  $h = Win; $r = New-Object Q67+RECT; [void][Q67]::GetWindowRect($h, [ref]$r); $w = $r.r - $r.l; $hh = $r.b - $r.t
  $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [void][Q67]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$out ${w}x$hh (PrintWindow)" }
function Shot([string]$out) {
  $h = Win; $r = New-Object Q67+RECT; [void][Q67]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($o.X, $o.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class IdlQ67 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double Sec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class CurQ67 {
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
function WRect { $h = Win; $r = New-Object Q67+RECT; [void][Q67]::GetWindowRect($h, [ref]$r); $c = New-Object Q67+RECT; [void][Q67]::GetClientRect($h, [ref]$c); "ventana ($($r.l),$($r.t)) $($r.r-$r.l)x$($r.b-$r.t) fisicos; cliente $($c.r)x$($c.b); zoomed=$([Q67]::IsZoomed($h)) escala=$(Scale)" }
switch ($Cmd) {
  'wrect' { WRect }
  'winsize' { # winsize w h : tamano de CLIENTE en px logicos
    $h = Win; [void][Q67]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300; $r = New-Object Q67+RECT; [void][Q67]::GetWindowRect($h, [ref]$r); $c = New-Object Q67+RECT; [void][Q67]::GetClientRect($h, [ref]$c)
    $dx = ($r.r-$r.l) - $c.r; $dy = ($r.b-$r.t) - $c.b; $s = Scale
    [void][Q67]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, [int]([double]$A[0]*$s)+$dx, [int]([double]$A[1]*$s)+$dy, 4); Start-Sleep -Milliseconds 800; WRect }
  'winpos' { $h = Win; $r = New-Object Q67+RECT; [void][Q67]::GetWindowRect($h, [ref]$r); [void][Q67]::SetWindowPos($h, [IntPtr]::Zero, [int]$A[0], [int]$A[1], $r.r-$r.l, $r.b-$r.t, 4); Start-Sleep -Milliseconds 400; WRect }
  'max' { [void][Q67]::ShowWindow((Win), 3); Start-Sleep -Milliseconds 900; WRect }
  'restore' { [void][Q67]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 900; WRect }
  'probe' { # probe x|y|nombre... (varios separados por ;) : mueve, esperza y lee el cursor del sistema
    foreach ($spec in ($A -join '|' -split ';')) { $q = $spec -split '\|'; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 500; MoveTo ([double]$q[0]+1) ([double]$q[1]); Start-Sleep -Milliseconds 400; "$($q[2]) ($($q[0]),$($q[1])): $([CurQ67]::Name())" } }
  'cursor' { Start-Sleep -Milliseconds 250; "cursor=" + [CurQ67]::Name() }
  'idle' { "idle {0:N0} s; LogonUI={1}" -f [IdlQ67]::Sec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s67t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "cmd = `"$QCMD`"`ncwd = '$($env:S67_CWD)'`nsocket = `"$Sock`"`n" -Encoding ASCII
    if ($env:S67_STATE) { Copy-Item $env:S67_STATE "$Dir\state\state.json" }   # estado inicial con varios proyectos (pestanas)
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; if ($env:S67_HELPER) { $env:AGM_HELPER_BIN = $env:S67_HELPER; $env:XDG_CACHE_HOME = '/tmp/agm-s67-cache'; $env:WSLENV = 'XDG_CACHE_HOME' }; if ($env:DEV58_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV58_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    # sin argumentos de CLI la app PERSISTE su estado (con --cwd/--session no lo hace): `start <exe> persist` usa solo config.toml
    $argl = if ($A.Count -gt 1 -and $A[1] -eq 'persist') { @() } else { @('--cmd',$QCMD,'--cwd',$env:S67_CWD,'--socket',$Sock,'--session','s67t-0') }
    $p = if ($argl.Count) { Start-Process -FilePath $A[0] -ArgumentList $argl -PassThru } else { Start-Process -FilePath $A[0] -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'kill' { # mata SOLO la app (no tmux): simula cerrar la ventana
    Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1; 'app cerrada (tmux intacto)' }
  'restart' { # reabre la app con el estado existente (sin borrar nada); A[0] = exe
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; if ($env:S67_HELPER) { $env:AGM_HELPER_BIN = $env:S67_HELPER; $env:XDG_CACHE_HOME = '/tmp/agm-s67-cache'; $env:WSLENV = 'XDG_CACHE_HOME' }; if ($env:DEV58_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:DEV58_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    $p = Start-Process -FilePath $A[0] -PassThru; $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h; "app pid=$($p.Id)" }
  'shot' { [void](Guard); Shot $A[0] }
  'key' { KeyCombo $A[0] }
  'type' { foreach ($ch in $A[0].ToCharArray()) { $k = [string]$ch; if ($k -eq ' ') { $k = 'space' }; KeyCombo $k } }
  'move' { MoveTo ([double]$A[0]) ([double]$A[1]) }
  'pshot' { PShot $A[0] }
  'macro' { # macro key:ctrl+s|type:x|sleep:1200|pshot:C:\x.png ... : varias ordenes en UN proceso (menos ventana para que otro agente robe el foco)
    foreach ($m in $A) { $k, $v = $m -split ':', 2
      switch ($k) { 'key' { KeyCombo $v } 'type' { foreach ($ch in $v.ToCharArray()) { $q = [string]$ch; if ($q -eq ' ') { $q = 'space' }; KeyCombo $q } } 'sleep' { Start-Sleep -Milliseconds ([int]$v) } 'pshot' { PShot $v } 'click' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; [Q67]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero) } 'dclick' { $xy = $v -split ','; MoveTo ([double]$xy[0]) ([double]$xy[1]); Start-Sleep -Milliseconds 150; FgOk; foreach ($n in 1..2) { [Q67]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } } } } }
  'click' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; FgOk; [Q67]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'wheel' { # wheel x y n : n muescas (positivo = arriba) sobre (x,y)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { [Q67]::mouse_event(0x800,0,0,$(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }),[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; FgOk; foreach ($k in 1..2) { [Q67]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'rclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q67]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q67]::mouse_event(16,0,0,0,[UIntPtr]::Zero) }
  'down' { [void](Guard); [Q67]::mouse_event(2,0,0,0,[UIntPtr]::Zero) }
  'up' { [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'drag' { # drag x0 y0 x1 y1 [png]: pulsa, mueve en pasos, captura A[4] a mitad, suelta
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; [Q67]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4) { Shot $A[4] }; [Q67]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) }
}
