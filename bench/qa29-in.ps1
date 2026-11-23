<#
 qa29-in.ps1 - QA 29: entrada REAL (SendInput por scancode / mouse_event) sobre una instancia de agcia con estado y socket propios
 y el helper del worktree aislado (AGM_HELPER_BIN=/tmp/qa29/agm-helper). Modelo: qa25-in.ps1 + gate20 (kbd).
 Uso: qa29-in.ps1 -Cmd <orden> -A 'arg1|arg2|...'
 Ordenes: start <exe> [wsl|win] [-> abre /tmp/qa29w o C:\Users\angel\dev\qa29-files] | stop | info [n] | shot <png> | key <teclas> | type <texto ascii>
          click x y | dclick x y | tclick x y | move x y | drag x0 y0 x1 y1 [png] | wheel x y delta | layout <040A|080A> | dead <kind> <letra> | altgr <sc-hex>
          tmuxcap | idle | fg
 Coordenadas x,y en px LOGICOS del area cliente. Antes de CADA inyeccion se exige primer plano = la app (si no, se aborta).
 Estado: C:\Users\angel\dev\qa29-in, socket qa29t.
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @())
$A = @($A | ForEach-Object { $_ -split '[|,]' })
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Q29 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint fl, uint dx, uint dy, uint d, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr LoadKeyboardLayout(string k, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static uint Tid(IntPtr h) { uint p; return GetWindowThreadProcessId(h, out p); }
  public static void Ex(ushort sc, bool ext, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = 8u | (up ? 2u : 0u) | (ext ? 1u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static long IdleMs() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return GetTickCount() - l.t; }
}
'@
[void][Q29]::SetProcessDPIAware()
$Dir = 'C:\Users\angel\dev\qa29-in'; $Sock = 'qa29t'; $PidFile = "$Dir\pid.txt"
# scancodes (set 1). ext = tecla extendida
$SC = @{ ctrl=0x1D; shift=0x2A; alt=0x38; esc=0x01; tab=0x0F; space=0x39; enter=0x1C; bs=0x0E; f4=0x3E; '1'=2;'2'=3;'3'=4;'4'=5;'5'=6;'6'=7;'7'=8;'8'=9;'9'=10;'0'=0x0B;'-'=0x35;'.'=0x34
  q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
$EXT = @{ left=0x4B; right=0x4D; up=0x48; down=0x50; home=0x47; end=0x4F; delete=0x53; pgup=0x49; pgdn=0x51 }
function AppProc { $id = [int](Get-Content $PidFile); Get-Process -Id $id -ErrorAction Stop }
function Win { $p = AppProc; [FG]::ByPid([uint32]$p.Id)[0] }
function Guard {
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
  $h = Win
  if ([FG]::GetForegroundWindow() -ne $h) { try { Set-AppForeground $h 3 } catch { throw "ABORTA: el primer plano no es la app ($($_.Exception.Message))" } }
  $h
}
function Scale { $h = Win; [Q29]::GetDpiForWindow($h) / 96.0 }
function ClientOrigin { $h = Win; $pt = New-Object Q29+POINT; [void][Q29]::ClientToScreen($h, [ref]$pt); $pt }
function MoveTo([double]$x, [double]$y) { [void](Guard); $s = Scale; $o = ClientOrigin; [void][Q29]::SetCursorPos([int]($o.X + $x * $s), [int]($o.Y + $y * $s)) }
function Down([string]$k) { if ($EXT.ContainsKey($k)) { [Q29]::Ex([uint16]$EXT[$k], $true, $false) } elseif ($SC.ContainsKey($k)) { [Q29]::Ex([uint16]$SC[$k], $false, $false) } else { throw "tecla desconocida $k" } }
function Up([string]$k) { if ($EXT.ContainsKey($k)) { [Q29]::Ex([uint16]$EXT[$k], $true, $true) } else { [Q29]::Ex([uint16]$SC[$k], $false, $true) } }
function KeyCombo([string]$combo) {
  $keys = @($combo.ToLower().Split('+'))
  [void](Guard)
  foreach ($k in $keys) { Down $k; Start-Sleep -Milliseconds 25 }
  Start-Sleep -Milliseconds 40
  [array]::Reverse($keys); foreach ($k in $keys) { Up $k; Start-Sleep -Milliseconds 25 }
}
function Shot([string]$out) {
  $h = Win; $r = New-Object Q29+RECT; [void][Q29]::GetClientRect($h, [ref]$r); $o = ClientOrigin
  $bmp = New-Object System.Drawing.Bitmap $r.r, $r.b; $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($o.X, $o.Y, 0, 0, $bmp.Size); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  "$out $($r.r)x$($r.b) escala=$(Scale)"
}
function Click1 { [Q29]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Q29]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
# tecla muerta por distribucion: (scancode, modificadores); en 080A el circunflejo es AltGr+{
$LY = @{ '040A' = @{ acute = @(0x28, @()); diaer = @(0x28, @(0x2A)); circ = @(0x1A, @(0x2A)) }
         '080A' = @{ acute = @(0x1A, @()); diaer = @(0x1A, @(0x2A)); circ = @(0x28, 'altgr') } }
function ScanTap([int]$code, [int[]]$mods = @()) {
  foreach ($m in $mods) { [Q29]::Ex([uint16]$m, $false, $false); Start-Sleep -Milliseconds 20 }
  [Q29]::Ex([uint16]$code, $false, $false); Start-Sleep -Milliseconds 30; [Q29]::Ex([uint16]$code, $false, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [Q29]::Ex([uint16]$m, $false, $true); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds 90
}
function AltGr([int]$code) {
  [Q29]::Ex(0x1D, $false, $false); Start-Sleep -Milliseconds 20; [Q29]::Ex(0x38, $true, $false); Start-Sleep -Milliseconds 20
  [Q29]::Ex([uint16]$code, $false, $false); Start-Sleep -Milliseconds 30; [Q29]::Ex([uint16]$code, $false, $true); Start-Sleep -Milliseconds 20
  [Q29]::Ex(0x38, $true, $true); Start-Sleep -Milliseconds 20; [Q29]::Ex(0x1D, $false, $true); Start-Sleep -Milliseconds 120
}
switch ($Cmd) {
  'start' {   # start <exe> <state.json (ruta Windows)> [script]  -> estado propio, helper aislado de QA (envoltura) y config temporal de claude
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state","$Dir\local" -Force | Out-Null
    Copy-Item $A[1] "$Dir\state\state.json"
    wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_HELPER_BIN = $(if ($env:QA29_HELPER) { $env:QA29_HELPER } else { '/tmp/qa29/helper-wrap.sh' }); $env:AGM_STATS = '1'
    $env:CLAUDE_CONFIG_DIR = $(if ($env:QA29_CFG) { $env:QA29_CFG } else { '/tmp/qa29cfg' }); $env:WSLENV = 'CLAUDE_CONFIG_DIR'
    if ($A.Count -gt 2 -and $A[2]) { $env:AGM_TEST_SCRIPT = (($A[2..($A.Count-1)]) -join ','); $env:AGM_TEST_STEP_MS = '1200' }   # ronda 2: los pasos del script llegan separados por la coma del -split de arriba
    $p = Start-Process -FilePath $A[0] -PassThru
    $p.Id | Set-Content $PidFile
    $h = Get-AppWindow $p; Start-Sleep -Seconds 3; Set-AppForeground $h
    "app pid=$($p.Id) escala=$(Scale)"
  }
  'shot' { [void](Guard); Shot $A[0] }
  'key' { KeyCombo $A[0] }
  'type' { foreach ($ch in $A[0].ToCharArray()) { $k = [string]$ch; if ($k -eq ' ') { $k = 'space' }; KeyCombo $k.ToLower() } }
  'move' { MoveTo ([double]$A[0]) ([double]$A[1]) }
  'click' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; Click1 }
  'dclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; Click1; Start-Sleep -Milliseconds 60; Click1 }
  'tclick' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 150; Click1; Start-Sleep -Milliseconds 60; Click1; Start-Sleep -Milliseconds 60; Click1 }
  'wheel' { MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 120; [Q29]::mouse_event(0x800,0,0,[BitConverter]::ToUInt32([BitConverter]::GetBytes([int]$A[2]),0),[UIntPtr]::Zero) }
  'drag' {
    MoveTo ([double]$A[0]) ([double]$A[1]); Start-Sleep -Milliseconds 200; [Q29]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 100
    $n = 12; foreach ($k in 1..$n) { MoveTo ([double]$A[0] + ([double]$A[2]-[double]$A[0])*$k/$n) ([double]$A[1] + ([double]$A[3]-[double]$A[1])*$k/$n); Start-Sleep -Milliseconds 40 }
    Start-Sleep -Milliseconds 300; if ($A.Count -gt 4 -and $A[4]) { Shot $A[4] }; [Q29]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
  'layout' {
    $h = Win; $tid = [Q29]::Tid($h); $l = [Q29]::LoadKeyboardLayout($(if ($A[0].Length -eq 8) { $A[0] } else { "0000$($A[0])" }), 0)
    [void][Q29]::PostMessage($h, 0x50, [IntPtr]::Zero, $l); Start-Sleep -Milliseconds 600
    $cur = [Q29]::GetKeyboardLayout($tid).ToInt64() -band 0xFFFF
    "layout activa: 0x$('{0:X}' -f $cur)"
    if ($A[0].Length -ne 8 -and $cur -ne [Convert]::ToInt32($A[0], 16)) { throw "no se pudo activar $($A[0])" } }
  'dead' {   # dead <layout> <kind> <letra>: tecla muerta + letra
    [void](Guard); $d = $LY[$A[0]][$A[1]]
    if ($d[1] -is [string]) { AltGr $d[0] } else { ScanTap $d[0] @($d[1]) }
    ScanTap ([int]$SC[$A[2]]) }
  'altgr' { [void](Guard); AltGr ([Convert]::ToInt32($A[0], 16)) }
  'scan' { [void](Guard); ScanTap ([Convert]::ToInt32($A[0], 16)) @(if ($A.Count -gt 1 -and $A[1]) { [Convert]::ToInt32($A[1], 16) }) }
  'tmuxcap' { wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock capture-pane -p -J -t '=qa29t-0:'" }
  'idle' { "idle=$([Q29]::IdleMs()/1000) s locked=$([bool](Get-Process LogonUI -ErrorAction SilentlyContinue)) fg=$([FG]::Describe([FG]::GetForegroundWindow()))" }
  'stop' { Remove-Item Env:CLAUDE_CONFIG_DIR,Env:WSLENV,Env:AGM_HOOKS_SETTINGS,Env:AGM_HELPER_BIN,Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue; try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
  'info' { "pid=$((AppProc).Id) escala=$(Scale) fg_ok=$([FG]::GetForegroundWindow() -eq (Win))"; Get-Content "$Dir\local\agm\logs\agm.log" -Tail ([int]($A[0] | ForEach-Object { if ($_) { $_ } else { 15 } })) -Encoding UTF8 }
}
