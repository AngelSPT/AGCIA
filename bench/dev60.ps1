<#
 dev60.ps1 - verificacion en Windows REAL de la story 60 (FR-41 b/c): pegar en la TERMINAL (imagen -> ruta de un PNG temporal en %TEMP%\agm-paste, texto, archivos CF_HDROP; Ctrl+V, Ctrl+Shift+V y clic derecho -> Pegar) y aviso en el editor, sobre el build --features test-hooks.
 Estado aislado (-Root), socket tmux propio dev60e, helper del worktree (AGM_HELPER_BIN). Formatos puestos con procesos STA aparte: SetImage, PNG registrado y CF_DIBV5 manual con alfa (imita a Recortes). Vacia el portapapeles al terminar.
   .\dev60.ps1 -Exe <agcia.exe> -Root <dir> -Out <capturas>
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out, [string]$Helper = '/tmp/dev60/agm-helper')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class In60 {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte sc, uint fl, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr LoadKeyboardLayout(string k, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  static void Send(ushort vk, ushort sc, uint fl) { var i = new IN[1]; i[0].type = 1; i[0].ki.vk = vk; i[0].ki.sc = sc; i[0].ki.fl = fl; SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static void Sc(ushort sc, bool ext, bool up) { Send(0, sc, 8u | (up ? 2u : 0u) | (ext ? 1u : 0u)); }
  public static void Uni(char c, bool up) { Send(0, (ushort)c, 4u | (up ? 2u : 0u)); }
}
'@
[void][In60]::SetProcessDPIAware()
$Sock = 'dev60e'
$fails = 0
$LogPath = "$Root\local\agm\logs\agm.log"
$fails = 0
function Ok($m) { Write-Host "ok:   $m" }
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }
function Check($n, $c, $d = '') { if ($c) { Ok $n } else { Fail "$n $d" } }
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
function LogText {
  if (-not (Test-Path $LogPath)) { return '' }
  try { $fs = New-Object IO.FileStream($LogPath, 'Open', 'Read', 'ReadWrite,Delete'); $sr = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8); $t = $sr.ReadToEnd(); $sr.Close(); $t } catch { '' }
}
function Wait-Log($rx, [int]$sec = 8, [int]$from = 0) {
  $t0 = Get-Date
  while (((Get-Date) - $t0).TotalSeconds -lt $sec) { $l = LogText; if ($l.Length -gt $from -and $l.Substring($from) -match $rx) { return $true }; Start-Sleep -Milliseconds 150 }
  return $false
}
function Mark { (LogText).Length }
function Since($m) { $l = LogText; if ($l.Length -gt $m) { $l.Substring($m) } else { '' } }
function Rect($h) { $r = New-Object In60+R; [void][In60]::GetWindowRect($h, [ref]$r); $r }
function Down($btn) { [In60]::mouse_event($(if ($btn -eq 'r') { 8 } else { 2 }), 0, 0, 0, [UIntPtr]::Zero) }
function Up($btn) { [In60]::mouse_event($(if ($btn -eq 'r') { 16 } else { 4 }), 0, 0, 0, [UIntPtr]::Zero) }
function Click($h, [int]$x, [int]$y, [string]$btn = 'l', [int]$wait = 400) {
  $r = Rect $h
  [void][In60]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 200
  Down $btn; Start-Sleep -Milliseconds 60; Up $btn
  Start-Sleep -Milliseconds $wait
}
# Arrastrar de (x1,y1) a (x2,y2) con pasos intermedios; -Ctrl mantiene Ctrl al soltar.
function Drag($h, [int]$x1, [int]$y1, [int]$x2, [int]$y2, [switch]$Ctrl) {
  $r = Rect $h
  [void][In60]::SetCursorPos($r.l + $x1, $r.t + $y1); Start-Sleep -Milliseconds 250
  Down 'l'; Start-Sleep -Milliseconds 120
  foreach ($i in 1..8) { [void][In60]::SetCursorPos($r.l + [int]($x1 + ($x2 - $x1) * $i / 8), $r.t + [int]($y1 + ($y2 - $y1) * $i / 8)); Start-Sleep -Milliseconds 60 }
  Start-Sleep -Milliseconds 250
  if ($Ctrl) { [In60]::keybd_event(0x11, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
  Up 'l'
  if ($Ctrl) { Start-Sleep -Milliseconds 60; [In60]::keybd_event(0x11, 0, 2, [UIntPtr]::Zero) }
  Start-Sleep -Milliseconds 600
}
$VK = @{ ctrl = 0x11; shift = 0x10; alt = 0x12; esc = 0x1B; enter = 0x0D; down = 0x28; up = 0x26; home = 0x24; end = 0x23; space = 0x20; delete = 0x2E; tab = 0x09; f2 = 0x71; left = 0x25; right = 0x27; backspace = 0x08; pagedown = 0x22; pageup = 0x21 }
function Vk($k) { if ($VK.ContainsKey($k)) { [byte]$VK[$k] } else { [byte][char]$k.ToUpper() } }
function Key([string]$chord, [int]$waitMs = 500) {
  $ks = $chord.Split('+') | ForEach-Object { Vk $_ }
  foreach ($k in $ks) { [In60]::keybd_event($k, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
  Start-Sleep -Milliseconds 60
  for ($i = $ks.Count - 1; $i -ge 0; $i--) { [In60]::keybd_event($ks[$i], 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
  Start-Sleep -Milliseconds $waitMs
}
# Texto Unicode (WM_CHAR vía SendInput KEYEVENTF_UNICODE): lo que llega por el camino de EntityInputHandler.
function Uni([string]$s) { foreach ($c in $s.ToCharArray()) { [In60]::Uni($c, $false); [In60]::Uni($c, $true); Start-Sleep -Milliseconds 25 }; Start-Sleep -Milliseconds 300 }
function Tap($sc, [switch]$ext, $mods = @(), [switch]$altgr) {
  if ($altgr) { [In60]::Sc(0x1D, $false, $false); Start-Sleep -Milliseconds 20; [In60]::Sc(0x38, $true, $false); Start-Sleep -Milliseconds 20 }
  foreach ($m in $mods) { [In60]::Sc($m, $false, $false); Start-Sleep -Milliseconds 20 }
  [In60]::Sc($sc, [bool]$ext, $false); Start-Sleep -Milliseconds 30
  [In60]::Sc($sc, [bool]$ext, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [In60]::Sc($m, $false, $true); Start-Sleep -Milliseconds 20 }
  if ($altgr) { [In60]::Sc(0x38, $true, $true); Start-Sleep -Milliseconds 20; [In60]::Sc(0x1D, $false, $true); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds 120
}
function Shot($p, $n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$n.png") | Out-Null }
function Sessions { Wsl "tmux -L $Sock list-sessions -F '#{session_name}' 2>/dev/null" }
function Pane($sess) { Wsl "tmux -L $Sock capture-pane -p -t $sess 2>/dev/null | sed -e 's/[[:space:]]*$//' | grep -v '^$' | tail -30" }
function Sha($p) { (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash }
function WSha($p) { (Wsl "sha256sum '$p' 2>/dev/null | cut -d' ' -f1").ToUpper() }

# Geometría medida en capturas de 1216x808 (ver docs/qa/47): título 32 + pestañas 34 + cabecera del árbol 24 -> primera fila.

function Start-App([string[]]$open, [hashtable]$env2 = @{}) {
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
  Remove-Item env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
  if ($env2.ContainsKey('AGM_HELPER_BIN')) { if ($env2['AGM_HELPER_BIN']) { $env:AGM_HELPER_BIN = $env2['AGM_HELPER_BIN'] } else { Remove-Item env:AGM_HELPER_BIN -ErrorAction SilentlyContinue } } else { $env:AGM_HELPER_BIN = $Helper }
  Remove-Item $LogPath -ErrorAction SilentlyContinue
  $args0 = @(); foreach ($o in $open) { $args0 += @('--open', $o) }
  $p = Start-Process -FilePath $Exe -ArgumentList $args0 -PassThru
  Remove-Item env:AGM_HELPER_BIN -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 9
  $h = Get-AppWindow $p; Set-AppForeground $h
  [void][In60]::SetWindowPos($h, [IntPtr]::Zero, 100, 60, 1216, 808, 4)
  Start-Sleep -Milliseconds 1200
  @{ p = $p; h = $h }
}
function Stop-App($a) { if ($a -and $a.p -and -not $a.p.HasExited) { Stop-Process -Id $a.p.Id -Force -ErrorAction SilentlyContinue }; Start-Sleep -Seconds 1; Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null }

$ROW0 = 103; $ROWH = 24; $TX = 70

$TEMPDIR = Join-Path $env:TEMP 'agm-paste'
$Scratch = Split-Path $Root -Leaf
function PngCheck($path, $label, $dim, $redBL) {
  $bytes = [IO.File]::ReadAllBytes($path); $sig = ($bytes[0..7] | ForEach-Object { '{0:X2}' -f $_ }) -join ''
  Check "$label firma PNG" ($sig -eq '89504E470D0A1A0A') $sig
  $i = [System.Drawing.Image]::FromFile($path); $d = "$($i.Width)x$($i.Height)"
  $px = $i.GetPixel(0, $i.Height - 1); $i.Dispose()
  Check "$label dimensiones $dim y abre con System.Drawing" ($d -eq $dim) $d
  if ($redBL) { Check "$label pixel inferior-izquierdo rojo (orden de filas y canales)" ($px.R -eq 255 -and $px.G -eq 0 -and $px.B -eq 0) "$($px.R),$($px.G),$($px.B)" }
}
$ImgPs = "$Root\img.ps1"
function Write-Helpers {
  Set-Content $ImgPs -Encoding UTF8 -Value @'
param([string]$Mode, [string]$Arg = '', [int]$W = 200, [int]$H = 120)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class CB {
  [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr h);
  [DllImport("user32.dll")] public static extern bool EmptyClipboard();
  [DllImport("user32.dll")] public static extern bool CloseClipboard();
  [DllImport("user32.dll")] public static extern IntPtr SetClipboardData(uint f, IntPtr h);
  [DllImport("kernel32.dll")] public static extern IntPtr GlobalAlloc(uint fl, UIntPtr n);
  [DllImport("kernel32.dll")] public static extern IntPtr GlobalLock(IntPtr h);
  [DllImport("kernel32.dll")] public static extern bool GlobalUnlock(IntPtr h);
  public static bool Put(uint fmt, byte[] d) { IntPtr h = GlobalAlloc(2, (UIntPtr)d.Length); IntPtr p = GlobalLock(h); Marshal.Copy(d, 0, p, d.Length); GlobalUnlock(h); return SetClipboardData(fmt, h) != IntPtr.Zero; }
}
"@
function NewBmp { $b = New-Object System.Drawing.Bitmap $W, $H
  for ($y = 0; $y -lt $H; $y++) { for ($x = 0; $x -lt $W; $x++) { $b.SetPixel($x, $y, [System.Drawing.Color]::FromArgb(255, [int](255 * $x / $W), [int](255 * $y / $H), 128)) } }
  $b }
switch ($Mode) {
  'setimage' { [System.Windows.Forms.Clipboard]::SetImage((NewBmp)) }
  'dibv5' {
    $hs = 124; $stride = $W * 4; $buf = New-Object byte[] ($hs + $stride * $H)
    [BitConverter]::GetBytes([int]$hs).CopyTo($buf, 0); [BitConverter]::GetBytes([int]$W).CopyTo($buf, 4); [BitConverter]::GetBytes([int]$H).CopyTo($buf, 8)
    [BitConverter]::GetBytes([uint16]1).CopyTo($buf, 12); [BitConverter]::GetBytes([uint16]32).CopyTo($buf, 14); [BitConverter]::GetBytes([int]3).CopyTo($buf, 16)
    [BitConverter]::GetBytes([uint32]0x00FF0000).CopyTo($buf, 40); [BitConverter]::GetBytes([uint32]0x0000FF00).CopyTo($buf, 44)
    [BitConverter]::GetBytes([uint32]0x000000FF).CopyTo($buf, 48); [BitConverter]::GetBytes([uint32]4278190080).CopyTo($buf, 52)
    [BitConverter]::GetBytes([uint32]0x73524742).CopyTo($buf, 56)
    for ($y = 0; $y -lt $H; $y++) { for ($x = 0; $x -lt $W; $x++) { $o = $hs + $y * $stride + $x * 4
      $buf[$o] = [byte]128; $buf[$o + 1] = [byte](255 * $y / $H); $buf[$o + 2] = [byte](255 * $x / $W); $buf[$o + 3] = 255 } }
    $buf[$hs] = 0; $buf[$hs + 1] = 0; $buf[$hs + 2] = 255; $buf[$hs + 3] = 255
    [void][CB]::OpenClipboard([IntPtr]::Zero); [void][CB]::EmptyClipboard(); [void][CB]::Put(17, $buf); [void][CB]::CloseClipboard() }
  'textfile' { [System.Windows.Forms.Clipboard]::SetText([IO.File]::ReadAllText($Arg, [Text.Encoding]::UTF8)) }
  'files' { $c = New-Object System.Collections.Specialized.StringCollection; foreach ($f in ($Arg -split '\|')) { [void]$c.Add($f) }; [System.Windows.Forms.Clipboard]::SetFileDropList($c) }
  'clear' { [System.Windows.Forms.Clipboard]::Clear() }
}
'@
}
function Clip([string]$mode, [string]$arg = 'none', [int]$w = 200, [int]$h = 120) { & powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -File $ImgPs -Mode $mode -Arg $arg -W $w -H $h | Out-Null; Start-Sleep -Milliseconds 500 }
function PaneAll { Wsl "tmux -L $Sock capture-pane -p -J -t t60 2>/dev/null | sed -e 's/[[:space:]]*$//'" }
function DblClick($h, [int]$x, [int]$y) {
  $r = Rect $h; [void][In60]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 200
  Down 'l'; Start-Sleep -Milliseconds 40; Up 'l'; Start-Sleep -Milliseconds 80; Down 'l'; Start-Sleep -Milliseconds 40; Up 'l'; Start-Sleep -Milliseconds 700
}
function Fg($a) { $fg = [FG]::GetForegroundWindow(); if ($fg -ne $a.h) { Set-AppForeground $a.h; Start-Sleep -Milliseconds 300 } }

Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local", $Out, "$Root\files" -Force | Out-Null
Write-Helpers
$L = '/tmp/dev60/proj'; if ($env:DEV60_CLAUDE) { $L = $env:DEV60_CLAUDE }
Wsl "rm -rf /tmp/dev60/proj; mkdir -p /tmp/dev60/proj; printf 'LA\n' > /tmp/dev60/proj/la.txt" | Out-Null
[IO.File]::WriteAllText("$Root\state\config.toml", "cmd = `"bash`"`nsocket = `"$Sock`"")
Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
# archivos del portapapeles (CF_HDROP), con nombres hostiles
$f1 = "$Root\files\normal ñandú.txt"; $f2 = "$Root\files\it's `$HOME `$(touch PWNED3) ;x `` .txt"
[IO.File]::WriteAllText($f1, "uno`n"); [IO.File]::WriteAllText($f2, "dos`n")
# texto de 100 KB con tildes y saltos de linea
$line = "áéíóú ñ ü - línea de prueba 0123456789 {0}`n"; $sb = New-Object Text.StringBuilder; $i = 0
while ($sb.Length -lt 102400) { [void]$sb.Append(($line -f $i)); $i++ }
$bigPath = "$Root\big.txt"; [IO.File]::WriteAllText($bigPath, $sb.ToString(), (New-Object Text.UTF8Encoding($false)))
$bigSha = Sha $bigPath
# campos para el aviso del editor
New-Item -ItemType Directory "$Root\ProyW" -Force | Out-Null; [IO.File]::WriteAllText("$Root\ProyW\ed.txt", "contenido`n")
$app = $null
$res = @{}
try {
  # arranque: una captura de 2 dias en agm-paste se borra al arrancar; una reciente se conserva
  New-Item -ItemType Directory $TEMPDIR -Force | Out-Null
  $old = Join-Path $TEMPDIR 'captura-vieja-s60.png'; $new = Join-Path $TEMPDIR 'captura-reciente-s60.png'
  [IO.File]::WriteAllText($old, 'x'); (Get-Item $old).LastWriteTime = (Get-Date).AddHours(-30)
  [IO.File]::WriteAllText($new, 'x')
  $app = Start-App @("$Root\ProyW", $L)
  $h = $app.h
  Start-Sleep -Seconds 2
  Check 'arranque: captura de 30 h borrada de agm-paste (hilo de fondo)' (-not (Test-Path $old))
  Check 'arranque: captura reciente conservada' (Test-Path $new)
  Remove-Item $new -Force -ErrorAction SilentlyContinue
  Shot $app.p '0-inicio'
  $TERMX = 760; $TERMY = 420
  Click $h 255 52 'l' 1200
  Click $h $TERMX $TERMY 'l' 500
  Wsl "tmux -L $Sock list-sessions -F '#{session_name}'" | Out-Null
  $sessName = (Wsl "tmux -L $Sock list-sessions -F '#{session_name}' | grep -v '^ProyW' | head -1")
  Write-Host "sesion tmux: $sessName"
  function PaneS { Wsl "tmux -L $Sock capture-pane -p -J -t '$sessName' 2>/dev/null | sed -e 's/[[:space:]]*`$//'" }
  function TypeLine([string]$s) { Uni $s; Key 'enter' 700 }

  # 1) imagen SetImage + Ctrl+V en terminal: ruta entrecomillada, sin Intro, el PNG existe desde WSL
  Fg $app; TypeLine 'echo LISTO60'
  Clip 'setimage'; Fg $app; $m = Mark; Key 'ctrl+v' 1800
  Wait-Log 'pegar: .*|pegar imagen' 8 $m | Out-Null; Start-Sleep -Milliseconds 1200
  $pane = PaneS; Shot $app.p '1-imagen-ctrlv'
  $last = (($pane -split "`n") | Where-Object { $_ } | Select-Object -Last 1)
  Write-Host "ultima linea: $last"
  $mt = [regex]::Match($last, "'(/mnt/c/[^']*agm-paste/captura-[^']*\.png)'")
  Check 'imagen+Ctrl+V: la ultima linea del prompt lleva la ruta /mnt/c/.../agm-paste/captura-*.png entre comillas simples' $mt.Success $last
  Check 'imagen+Ctrl+V: la linea NO se ejecuto (sigue en el prompt, sin salida de error)' ($last -match '\$ .*captura' -or $last -match "^[^ ]*.*'/mnt/c") $last
  if ($mt.Success) {
    $wp = $mt.Groups[1].Value
    $t = Wsl "test -f '$wp' && echo SI || echo NO"; Check 'imagen+Ctrl+V: test -f desde WSL (legible por 9P)' ($t -eq 'SI') $wp
    $sig = Wsl "head -c8 '$wp' | od -An -tx1 | tr -d ' \n'"; Check 'imagen+Ctrl+V: es un PNG valido (firma)' ($sig -eq '89504e470d0a1a0a') $sig
    $res.png1 = $wp
    $localp = (Wsl "wslpath -w '$wp'"); Check 'imagen+Ctrl+V: el PNG esta bajo %TEMP%\agm-paste' ($localp -like "$TEMPDIR*") $localp
    Wsl "cp '$wp' /mnt/c/Users/angel/dev/$Scratch/p1.png" | Out-Null
    PngCheck "$Root\p1.png" 'imagen+Ctrl+V' '200x120' $false
  }
  Fg $app; Key 'ctrl+u' 400

  # 2) DIBV5 con alfa + clic derecho -> Pegar (menu propio)
  Clip 'dibv5' 'none' 64 48
  Fg $app; $m = Mark; Click $h $TERMX $TERMY 'r' 700; Shot $app.p '2-menu'
  Fg $app; Click $h ($TERMX + 40) ($TERMY + 42) 'l' 1800
  Wait-Log 'pegar imagen' 8 $m | Out-Null; Start-Sleep -Milliseconds 1200
  $pane = PaneS; Shot $app.p '3-menu-pegar'
  $last = (($pane -split "`n") | Where-Object { $_ } | Select-Object -Last 1)
  $mt = [regex]::Match($last, "'(/mnt/c/[^']*agm-paste/captura-[^']*\.png)'")
  Check 'DIBV5 + menu Pegar: inserta la ruta del 2.o PNG' ($mt.Success -and $mt.Groups[1].Value -ne $res.png1) $last
  if ($mt.Success) {
    Wsl "cp '$($mt.Groups[1].Value)' /mnt/c/Users/angel/dev/$Scratch/p2.png" | Out-Null
    PngCheck "$Root\p2.png" 'DIBV5+menu' '64x48' $true
  }
  Fg $app; Key 'ctrl+u' 400
  $n = @(Get-ChildItem $TEMPDIR -Filter 'captura-*.png').Count
  Check "agm-paste contiene los 2 PNG de esta sesion ($n)" ($n -eq 2)

  # 3) texto multilinea (bracketed paste de bash): no se ejecuta nada; con 100 KB llega integro
  [IO.File]::WriteAllText("$Root\ml.txt", "touch /tmp/dev60/PWNED1`ntouch /tmp/dev60/PWNED2 # ñ", (New-Object Text.UTF8Encoding($false)))
  Clip 'textfile' "$Root\ml.txt"; Fg $app; Key 'ctrl+v' 1200
  $pane = PaneS; Shot $app.p '4-texto-multilinea'
  Check 'texto multilinea + Ctrl+V: aparece en el prompt' ($pane -match 'PWNED1' -and $pane -match 'PWNED2')
  $t = Wsl "test -e /tmp/dev60/PWNED1 -o -e /tmp/dev60/PWNED2 && echo EXISTE || echo NO"; Check 'texto multilinea: NO se ejecuto (bracketed paste, sin Intro)' ($t -eq 'NO') $t
  Fg $app; Key 'ctrl+u' 400; Key 'ctrl+u' 400
  Wsl "rm -f /tmp/dev60/big.txt" | Out-Null
  Fg $app; TypeLine 'cat > /tmp/dev60/big.txt'
  Clip 'textfile' $bigPath; Fg $app; Key 'ctrl+v' 6000
  Fg $app; Key 'ctrl+d' 500; Key 'ctrl+d' 1500
  $got = (Wsl "sha256sum /tmp/dev60/big.txt | cut -d' ' -f1").ToUpper()
  Check '100 KB con tildes y saltos de linea llega integro a cat > f (sha256)' ($got -eq $bigSha.ToUpper()) "$got vs $bigSha"
  Shot $app.p '5-100kb'

  # 4) archivos CF_HDROP con nombres hostiles
  Fg $app; TypeLine 'ls -1 -- ';
  Fg $app; Key 'ctrl+u' 300
  Clip 'files' "$f1|$f2"
  Fg $app; Uni 'ls -1 '; Key 'ctrl+v' 1500
  $pane = PaneS; Shot $app.p '6-archivos-pegados'
  $last = (($pane -split "`n") | Where-Object { $_ } | Select-Object -Last 1)
  Write-Host "ultima linea: $last"
  Check 'CF_HDROP: rutas /mnt/c/... entre comillas simples, sin Intro' ($last -match "ls -1 '/mnt/c/.*normal ñandú\.txt' '/mnt/c/") $last
  Fg $app; Key 'enter' 1500
  $pane = PaneS; Shot $app.p '7-ls-archivos'
  Check 'ls con las dos rutas pegadas lista ambas (sin "No such file")' ($pane -match 'normal ñandú\.txt' -and $pane -match 'it.{1,4}s \$HOME' -and ($pane -notmatch 'No such file'))
  $t = Wsl "find /tmp/dev60 / -maxdepth 3 -name 'PWNED3' 2>/dev/null | head -1"; Check 'nombre con $(touch PWNED3): no se ejecuto' ([string]::IsNullOrEmpty($t)) $t

  # 5) portapapeles vacio: Ctrl+V = 0x16 ; Ctrl+Shift+V avisa
  Fg $app; TypeLine 'stty lnext undef; cat -v'
  Clip 'clear'; Fg $app; Key 'ctrl+v' 600; Key 'enter' 900
  $pane = PaneS; Shot $app.p '8-ctrlv-vacio'
  Check 'Ctrl+V con el portapapeles vacio envia 0x16 (cat -v muestra ^V)' ($pane -match '\^V') ($pane -split "`n" | Select-Object -Last 4 | Out-String)
  Fg $app; Key 'ctrl+c' 500
  $m = Mark; Fg $app; Key 'ctrl+shift+v' 800
  $l = Since $m; Check 'Ctrl+Shift+V con el portapapeles vacio: aviso discreto (log) y la app sigue' ($l -match 'pegar: .*vac' -and -not $app.p.HasExited) $l
  Shot $app.p '9-aviso-vacio'

  # 6) el editor: imagen -> avisa y no pega
  Fg $app; TypeLine 'echo FIN'
  Clip 'setimage'
  Click $h 132 52 'l' 1200
  Click $h 70 103 'l' 400; Shot $app.p 'a-arbol'
  $m = Mark; Fg $app; DblClick $h 70 103
  Shot $app.p 'b-editor'
  Key 'ctrl+v' 800
  $l = Since $m; Shot $app.p 'c-editor-aviso'
  Check 'editor con imagen: avisa y no pega (log editor)' ($l -match 'editor: El editor no puede pegar') $l
  $ed = [IO.File]::ReadAllText("$Root\ProyW\ed.txt"); Check 'editor: el archivo no cambio' ($ed -eq "contenido`n")
  Check 'la app sigue viva' (-not $app.p.HasExited)

  # 6a) QA 56 O1: con el foco en el editor, Ctrl+Shift+D abre un terminal y el teclado va a él
  Fg $app; Key 'ctrl+shift+d' 4000
  Uni 'echo O1OK'; Key 'enter' 1200
  $tx = Wsl "for s in `$(tmux -L $Sock list-sessions -F '#{session_name}' | grep '^ProyW'); do tmux -L $Sock capture-pane -p -t `$s; done"
  Shot $app.p 'f-o1'
  Check 'O1: tras Ctrl+Shift+D desde el editor lo tecleado llega al terminal nuevo' ($tx -match 'O1OK')
  $ed = [IO.File]::ReadAllText("$Root\ProyW\ed.txt"); Check 'O1: el editor no recibio el texto' ($ed -eq "contenido`n")
  # 6b) claude real en primer plano (solo con DEV60_CLAUDE=1): Ctrl+V con imagen inserta la ruta y claude la adjunta
  if ($env:DEV60_CLAUDE) {
    Click $h 255 52 'l' 1200; Click $h $TERMX $TERMY 'l' 500
    Fg $app; TypeLine 'claude'; Start-Sleep -Seconds 12
    $pane = PaneS; Shot $app.p 'd-claude-inicio'; Write-Host ("claude pane inicio: " + (($pane -split "`n" | Select-Object -Last 12) -join ' | '))
    Clip 'setimage'; Fg $app; Key 'ctrl+v' 3000
    $pane = PaneS; Shot $app.p 'e-claude-ctrlv'; Write-Host ("claude pane tras Ctrl+V: " + (($pane -split "`n" | Select-Object -Last 12) -join ' | '))
    Check 'claude en primer plano: tras Ctrl+V aparece la imagen adjunta o la ruta' ($pane -match 'Image #1|agm-paste') 
    Key 'esc' 400; Key 'ctrl+c' 400; Key 'ctrl+c' 600; Key 'ctrl+d' 800
  }
  # 7) cierre normal: se borran los PNG de esta instancia
  Clip 'clear'
  $before = @(Get-ChildItem $TEMPDIR -Filter 'captura-*.png' -ErrorAction SilentlyContinue).Count
  [void]$app.p.CloseMainWindow(); [void]$app.p.WaitForExit(15000)
  Start-Sleep -Seconds 1
  $after = @(Get-ChildItem $TEMPDIR -Filter 'captura-*.png' -ErrorAction SilentlyContinue).Count
  Check "cierre normal: los PNG de la sesion se borran ($before -> $after)" ($before -ge 2 -and $after -eq 0)
} finally {
  Clip 'clear'
  if ($app) { Stop-App $app }
}
Remove-Item $TEMPDIR -Recurse -Force -ErrorAction SilentlyContinue
Wsl "rm -rf /tmp/dev60" | Out-Null
Write-Host "FALLOS: $fails"
