<#
 qa61-in.ps1 - Story 61 (derivado de qa58-in.ps1): entrada REAL (SendInput/SetCursorPos/mouse_event) sobre una instancia de agcia con estado y socket propios.
 Uso: in24.ps1 -Cmd <orden> -A 'arg1|arg2|...'.  Subórdenes:  start <exe> | shot <png> | key <teclas> | type <texto> | click <x> <y> | move <x> <y> | down | up | stop | find <png> <hex> | info
 Coordenadas x,y en px LÓGICOS del área cliente (origen arriba-izquierda de la ventana de la app). Antes de CADA inyección se exige
 que el primer plano sea la app; si no, se aborta (no se toca otra ventana). Estado: C:\Users\angel\dev\agm-qa61\run, socket qa61t.
 Teclas: 'ctrl+shift+w', 'esc', 'tab', 'space', 'enter', letras. Aislamiento: LOCALAPPDATA/AGM_STATE_DIR de prueba.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '\|' })   # con -File los argumentos van en una sola cadena separada por |
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q61 {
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
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W61 {
  [StructLayout(LayoutKind.Sequential)] public struct P { public int x, y; }
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out P p);
  public static uint PidUnderCursor() { P p; GetCursorPos(out p); IntPtr h = WindowFromPoint(p); if (h == IntPtr.Zero) return 0; IntPtr r = GetAncestor(h, 2); uint pid; GetWindowThreadProcessId(r == IntPtr.Zero ? h : r, out pid); return pid; }
}
'@
$script:Extra = @()
function CurGuard { Start-Sleep -Milliseconds 20; $u = [W61]::PidUnderCursor(); $ok = @([int](Get-Content $PidFile)) + $script:Extra
  if ($ok -notcontains [int]$u) { [Q61]::Sc(0x01,$false); [Q61]::Sc(0x01,$true); Start-Sleep -Milliseconds 100; [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero); throw "ABORTA: bajo el cursor hay una ventana ajena (pid=$u)" } }
[void][Q61]::SetProcessDPIAware()
$Dir = 'C:\Users\angel\dev\agm-qa61\run'; $Sock = 'qa61t'; $PidFile = "$Dir\pid.txt"
$CwdS = if ($env:QA61_CWD) { $env:QA61_CWD } else { 'C:\Users\angel\dev\agm-qa61\files' }
$QCMD = if ($env:QA61_CMD) { $env:QA61_CMD } else { 'bash' }
$SC = @{ ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; backspace=0x0E; delete=0x53; tab=0x0F; space=0x39; enter=0x1C; left=0x4B; right=0x4D; home=0x47; end=0x4F; pageup=0x49; pagedown=0x51; up=0x48; down=0x50; '1'=2;'4'=5;'2'=3;'3'=4;'0'=0x0B;'-'=0x35
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard { $h = Win; if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }; $h }
function Scale { $h = Win; [Q61]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object Q61+POINT; [void][Q61]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { $h = Guard; $s = Scale; $o = ClientOrigin; [void][Q61]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)); CurGuard }
function KeyCombo([string]$combo) {
  $keys = $combo.ToLower().Split('+'); $codes = $keys | ForEach-Object { if (-not $SC.ContainsKey($_)) { throw "tecla desconocida $_" }; [uint16]$SC[$_] }
  [void](Guard)
  foreach ($c in $codes) { [Q61]::Sc($c, $false); Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($codes); foreach ($c in $codes) { [Q61]::Sc($c, $true); Start-Sleep -Milliseconds 25 }
}
function Shot([string]$out) {
  $h = Win; $r = New-Object Q61+RECT; [void][Q61]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($o.X, $o.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class IdlQ61 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double Sec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class CurQ61 {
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
function WRect { $h = Win; $r = New-Object Q61+RECT; [void][Q61]::GetWindowRect($h, [ref]$r); $c = New-Object Q61+RECT; [void][Q61]::GetClientRect($h, [ref]$c); "ventana ($($r.l),$($r.t)) $($r.r-$r.l)x$($r.b-$r.t) fisicos; cliente $($c.r)x$($c.b); zoomed=$([Q61]::IsZoomed($h)) escala=$(Scale)" }
switch ($Cmd) {
  'wrect' { WRect }
  'winsize' { # winsize w h : tamano de CLIENTE en px logicos
    $h = Win; [void][Q61]::ShowWindow($h, 9); Start-Sleep -Milliseconds 300; $r = New-Object Q61+RECT; [void][Q61]::GetWindowRect($h, [ref]$r); $c = New-Object Q61+RECT; [void][Q61]::GetClientRect($h, [ref]$c)
    $dx = ($r.r-$r.l) - $c.r; $dy = ($r.b-$r.t) - $c.b; $s = Scale
    [void][Q61]::SetWindowPos($h, [IntPtr]::Zero, $r.l, $r.t, [int]([double]$A[0]*$s)+$dx, [int]([double]$A[1]*$s)+$dy, 4); Start-Sleep -Milliseconds 800; WRect }
  'winpos' { $h = Win; $r = New-Object Q61+RECT; [void][Q61]::GetWindowRect($h, [ref]$r); [void][Q61]::SetWindowPos($h, [IntPtr]::Zero, [int]$A[0], [int]$A[1], $r.r-$r.l, $r.b-$r.t, 4); Start-Sleep -Milliseconds 400; WRect }
  'max' { [void][Q61]::ShowWindow((Win), 3); Start-Sleep -Milliseconds 900; WRect }
  'restore' { [void][Q61]::ShowWindow((Win), 9); Start-Sleep -Milliseconds 900; WRect }
  'probe' { # probe x|y|nombre... (varios separados por ;) : mueve, esperza y lee el cursor del sistema
    foreach ($spec in ($A -join '|' -split ';')) { $q = $spec -split '\|'; MoveTo ([double]$q[0]) ([double]$q[1]); Start-Sleep -Milliseconds 500; MoveTo ([double]$q[0]+1) ([double]$q[1]); Start-Sleep -Milliseconds 400; "$($q[2]) ($($q[0]),$($q[1])): $([CurQ61]::Name())" } }
  'cursor' { Start-Sleep -Milliseconds 250; "cursor=" + [CurQ61]::Name() }
  'idle' { "idle {0:N0} s; LogonUI={1}" -f [IdlQ61]::Sec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L qa61t kill-server 2>/dev/null; true' | Out-Null
    Set-Content "$Dir\state\config.toml" "cmd = `"$QCMD`"`ncwd = '$CwdS'`nsocket = `"$Sock`"`n" -Encoding ASCII
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; if ($env:QA61_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:QA61_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    # sin argumentos de CLI la app PERSISTE su estado (con --cwd/--session no lo hace): `start <exe> persist` usa solo config.toml
    $argl = if ($A.Count -gt 1 -and $A[1] -eq 'persist') { @() } else { @('--cmd',$QCMD,'--cwd',$CwdS,'--socket',$Sock,'--session','qa61t-0') }
    $p = if ($argl.Count) { Start-Process -FilePath $A[0] -ArgumentList $argl -PassThru } else { Start-Process -FilePath $A[0] -PassThru }
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'kill' { # mata SOLO la app (no tmux): simula cerrar la ventana
    Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 1; 'app cerrada (tmux intacto)' }
  'restart' { # reabre la app con el estado existente (sin borrar nada); A[0] = exe
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_STATS = '1'; if ($env:QA61_SCRIPT) { $env:AGM_TEST_SCRIPT = $env:QA61_SCRIPT; $env:AGM_TEST_STEP_MS = '1500' } else { Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
    $p = Start-Process -FilePath $A[0] -PassThru; $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h; "app pid=$($p.Id)" }
  'shot' { [void](Guard); Shot $A[0] }
  'key' { KeyCombo $A[0] }
  'type' { foreach ($ch in $A[0].ToCharArray()) { $k = [string]$ch; if ($k -eq ' ') { $k = 'space' }; KeyCombo $k } }
  'move' { MoveTo ([double]$A[0]) ([double]$A[1]) }
  'click' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'wheel' { # wheel x y n : n muescas (positivo = arriba) sobre (x,y)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; $n = [int]$A[2]
    foreach ($k in 1..[math]::Abs($n)) { [Q61]::mouse_event(0x800,0,0,$(if ($n -ge 0) { [uint32]120 } else { [uint32]4294967176 }),[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; foreach ($k in 1..2) { [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 } }
  'rclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q61]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q61]::mouse_event(16,0,0,0,[UIntPtr]::Zero) }
  'down' { [void](Guard); [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero) }
  'up' { [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'drag' { # drag x0 y0 x1 y1 [png]: pulsa, mueve en pasos, captura A[4] a mitad, suelta
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4) { Shot $A[4] }; [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'sdrag' { # igual que drag pero con Mayus mantenida al soltar (S124: rutas absolutas)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; [Q61]::Sc(0x2A, $false); Start-Sleep -Milliseconds 150; if ($A.Count -gt 4) { Shot $A[4] }; [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 200; [Q61]::Sc(0x2A, $true) }
  'extdrag' { # extdrag <rutas Windows separadas por ;> <srcX> <srcY> <x> <y> [shift] [png] : fuente OLE REAL (ventana propia naranja, DoDragDrop con CF_HDROP) -> (x,y) cliente de la app
    $src = "$env:TEMP\agm-qa61-dragsrc.ps1"
    Set-Content $src -Encoding UTF8 -Value @'
param([string]$Paths, [int]$X, [int]$Y)
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.Location = New-Object Drawing.Point($X, $Y); $f.Size = New-Object Drawing.Size(220, 70); $f.TopMost = $true; $f.ShowInTaskbar = $false
$l = New-Object System.Windows.Forms.Label; $l.Dock = 'Fill'; $l.Text = 'ARRASTRAR'; $l.BackColor = [Drawing.Color]::Orange; $l.TextAlign = 'MiddleCenter'
$l.Add_MouseDown({ Set-Content "$env:TEMP\agm-qa61-dd0.txt" 'mousedown' -Encoding ASCII;
  $c = New-Object System.Collections.Specialized.StringCollection
  foreach ($p in ($Paths -split ';')) { [void]$c.Add($p) }
  $d = New-Object System.Windows.Forms.DataObject; $d.SetFileDropList($c)
  $r = $l.DoDragDrop($d, [System.Windows.Forms.DragDropEffects]::Copy -bor [System.Windows.Forms.DragDropEffects]::Move); Set-Content "$env:TEMP\agm-qa61-dd.txt" "resultado=$r" -Encoding ASCII
})
$f.Controls.Add($l)
[System.Windows.Forms.Application]::Run($f)
'@
    [void](Guard); $sx = [int]$A[1]; $sy = [int]$A[2]; $shift = ($A.Count -gt 5 -and $A[5] -eq 'shift')
    $dp = Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @('-STA','-NoProfile','-ExecutionPolicy','Bypass','-File',$src,'-Paths',('"'+$A[0]+'"'),'-X',$sx,'-Y',$sy) -PassThru
    Start-Sleep -Milliseconds 2500
    try {
      [void](Guard)  # la fuente (TopMost) debe cubrir SOLO la propia app: sx,sy dentro de la ventana de prueba
      $script:Extra = @([int]$dp.Id); $o0 = ClientOrigin; $s0 = Scale; [void][Q61]::SetCursorPos([int]($o0.X + [double]$A[3]*$s0), [int]($o0.Y + [double]$A[4]*$s0)); CurGuard; [void][Q61]::SetCursorPos($sx + 110, $sy + 35); CurGuard; Start-Sleep -Milliseconds 300; [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 250
      $h = Win; $s = Scale; $o = ClientOrigin; $tx = $o.X + [double]$A[3]*$s; $ty = $o.Y + [double]$A[4]*$s
      foreach ($k in 1..14) { [void][Q61]::SetCursorPos([int](($sx+110) + ($tx-($sx+110))*$k/14), [int](($sy+35) + ($ty-($sy+35))*$k/14)); CurGuard; Start-Sleep -Milliseconds 70 }
      Start-Sleep -Milliseconds 400
      if ($shift) { [Q61]::Sc(0x2A, $false); Start-Sleep -Milliseconds 150 }
      if ($A.Count -gt 6) { Shot $A[6] }
      [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 400
      if ($shift) { [Q61]::Sc(0x2A, $true) }
    } finally { Start-Sleep -Milliseconds 800; Stop-Process -Id $dp.Id -Force -ErrorAction SilentlyContinue; Remove-Item $src -ErrorAction SilentlyContinue; Get-Content "$env:TEMP\agm-qa61-dd0.txt","$env:TEMP\agm-qa61-dd.txt" -ErrorAction SilentlyContinue; Remove-Item "$env:TEMP\agm-qa61-dd0.txt","$env:TEMP\agm-qa61-dd.txt" -ErrorAction SilentlyContinue } }
  'outdrag' { # outdrag x0 y0 sx sy : arrastra una fila del arbol FUERA de la ventana (sx,sy en pantalla) y CANCELA con Esc antes de soltar (no suelta nada en ventanas ajenas)
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; [Q61]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $o = ClientOrigin; $s = Scale; $x0 = $o.X + [double]$A[0]*$s; $y0 = $o.Y + [double]$A[1]*$s; $tx = [double]$A[2]; $ty = [double]$A[3]
    try { foreach ($k in 1..16) { [void][Q61]::SetCursorPos([int]($x0 + ($tx-$x0)*$k/16), [int]($y0 + ($ty-$y0)*$k/16)); Start-Sleep -Milliseconds 60 }
      Start-Sleep -Milliseconds 900 } finally { [Q61]::Sc(0x01,$false); Start-Sleep -Milliseconds 50; [Q61]::Sc(0x01,$true); Start-Sleep -Milliseconds 300; [Q61]::mouse_event(4,0,0,0,[UIntPtr]::Zero) } }
  'srclick' { # clic derecho con Mayus mantenida
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; [Q61]::Sc(0x2A, $false); Start-Sleep -Milliseconds 60; [Q61]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Q61]::mouse_event(16,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [Q61]::Sc(0x2A, $true) }
  'clip' { # clip text <archivo> | image | clear | files <a|b>   (proceso STA aparte)
    $m = $A[0]; $arg = if ($A.Count -gt 1) { ($A[1..($A.Count-1)] -join '|') } else { 'x' }
    & powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\qa60-clip.ps1" -Mode $m -Arg $arg | Out-Null; 'ok' }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) }
}
