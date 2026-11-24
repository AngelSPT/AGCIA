<#
 dev59.ps1 - verificacion en Windows REAL de la story 59 (FR-41 a): pegar IMAGEN del portapapeles en el arbol (Ctrl+V y clic derecho -> Pegar), proyecto Windows y WSL, sobre el build --features test-hooks.
 Estado aislado (-Root), socket tmux propio dev59e, helper del worktree (AGM_HELPER_BIN). Formatos puestos con procesos STA aparte: SetImage, PNG registrado y CF_DIBV5 manual con alfa (imita a Recortes). Vacia el portapapeles al terminar.
   .\dev59.ps1 -Exe <agcia.exe> -Root <dir> -Out <capturas>
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out, [string]$Helper = '/tmp/dev59/agm-helper')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class In47 {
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
[void][In47]::SetProcessDPIAware()
$Sock = 'dev59e'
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
function Rect($h) { $r = New-Object In47+R; [void][In47]::GetWindowRect($h, [ref]$r); $r }
function Down($btn) { [In47]::mouse_event($(if ($btn -eq 'r') { 8 } else { 2 }), 0, 0, 0, [UIntPtr]::Zero) }
function Up($btn) { [In47]::mouse_event($(if ($btn -eq 'r') { 16 } else { 4 }), 0, 0, 0, [UIntPtr]::Zero) }
function Click($h, [int]$x, [int]$y, [string]$btn = 'l', [int]$wait = 400) {
  $r = Rect $h
  [void][In47]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 200
  Down $btn; Start-Sleep -Milliseconds 60; Up $btn
  Start-Sleep -Milliseconds $wait
}
# Arrastrar de (x1,y1) a (x2,y2) con pasos intermedios; -Ctrl mantiene Ctrl al soltar.
function Drag($h, [int]$x1, [int]$y1, [int]$x2, [int]$y2, [switch]$Ctrl) {
  $r = Rect $h
  [void][In47]::SetCursorPos($r.l + $x1, $r.t + $y1); Start-Sleep -Milliseconds 250
  Down 'l'; Start-Sleep -Milliseconds 120
  foreach ($i in 1..8) { [void][In47]::SetCursorPos($r.l + [int]($x1 + ($x2 - $x1) * $i / 8), $r.t + [int]($y1 + ($y2 - $y1) * $i / 8)); Start-Sleep -Milliseconds 60 }
  Start-Sleep -Milliseconds 250
  if ($Ctrl) { [In47]::keybd_event(0x11, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
  Up 'l'
  if ($Ctrl) { Start-Sleep -Milliseconds 60; [In47]::keybd_event(0x11, 0, 2, [UIntPtr]::Zero) }
  Start-Sleep -Milliseconds 600
}
$VK = @{ ctrl = 0x11; shift = 0x10; alt = 0x12; esc = 0x1B; enter = 0x0D; down = 0x28; up = 0x26; home = 0x24; end = 0x23; space = 0x20; delete = 0x2E; tab = 0x09; f2 = 0x71; left = 0x25; right = 0x27; backspace = 0x08; pagedown = 0x22; pageup = 0x21 }
function Vk($k) { if ($VK.ContainsKey($k)) { [byte]$VK[$k] } else { [byte][char]$k.ToUpper() } }
function Key([string]$chord, [int]$waitMs = 500) {
  $ks = $chord.Split('+') | ForEach-Object { Vk $_ }
  foreach ($k in $ks) { [In47]::keybd_event($k, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
  Start-Sleep -Milliseconds 60
  for ($i = $ks.Count - 1; $i -ge 0; $i--) { [In47]::keybd_event($ks[$i], 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
  Start-Sleep -Milliseconds $waitMs
}
# Texto Unicode (WM_CHAR vía SendInput KEYEVENTF_UNICODE): lo que llega por el camino de EntityInputHandler.
function Uni([string]$s) { foreach ($c in $s.ToCharArray()) { [In47]::Uni($c, $false); [In47]::Uni($c, $true); Start-Sleep -Milliseconds 25 }; Start-Sleep -Milliseconds 300 }
function Tap($sc, [switch]$ext, $mods = @(), [switch]$altgr) {
  if ($altgr) { [In47]::Sc(0x1D, $false, $false); Start-Sleep -Milliseconds 20; [In47]::Sc(0x38, $true, $false); Start-Sleep -Milliseconds 20 }
  foreach ($m in $mods) { [In47]::Sc($m, $false, $false); Start-Sleep -Milliseconds 20 }
  [In47]::Sc($sc, [bool]$ext, $false); Start-Sleep -Milliseconds 30
  [In47]::Sc($sc, [bool]$ext, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [In47]::Sc($m, $false, $true); Start-Sleep -Milliseconds 20 }
  if ($altgr) { [In47]::Sc(0x38, $true, $true); Start-Sleep -Milliseconds 20; [In47]::Sc(0x1D, $false, $true); Start-Sleep -Milliseconds 20 }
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
  [void][In47]::SetWindowPos($h, [IntPtr]::Zero, 100, 60, 1216, 808, 4)
  Start-Sleep -Milliseconds 1200
  @{ p = $p; h = $h }
}
function Stop-App($a) { if ($a -and $a.p -and -not $a.p.HasExited) { Stop-Process -Id $a.p.Id -Force -ErrorAction SilentlyContinue }; Start-Sleep -Seconds 1; Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null }

$ROW0 = 103; $ROWH = 24; $TX = 70
function RowY([int]$i) { $ROW0 + $ROWH * $i }
$ImgPs = "$Root\img.ps1"
function Write-Helpers {
  Set-Content $ImgPs -Encoding UTF8 -Value @'
param([string]$Mode, [int]$W = 200, [int]$H = 120)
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
  'png' { $b = NewBmp; $ms = New-Object IO.MemoryStream; $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
          $d = New-Object System.Windows.Forms.DataObject; $d.SetData('PNG', $ms); [System.Windows.Forms.Clipboard]::SetDataObject($d, $true) }
  'dibv5' { # CF_DIBV5 32 bpp BI_BITFIELDS con mascaras BGRA y alfa, de abajo arriba; imita a Recortes
    $hs = 124; $stride = $W * 4; $buf = New-Object byte[] ($hs + $stride * $H)
    [BitConverter]::GetBytes([int]$hs).CopyTo($buf, 0); [BitConverter]::GetBytes([int]$W).CopyTo($buf, 4); [BitConverter]::GetBytes([int]$H).CopyTo($buf, 8)
    [BitConverter]::GetBytes([uint16]1).CopyTo($buf, 12); [BitConverter]::GetBytes([uint16]32).CopyTo($buf, 14); [BitConverter]::GetBytes([int]3).CopyTo($buf, 16)
    [BitConverter]::GetBytes([uint32]0x00FF0000).CopyTo($buf, 40); [BitConverter]::GetBytes([uint32]0x0000FF00).CopyTo($buf, 44)
    [BitConverter]::GetBytes([uint32]0x000000FF).CopyTo($buf, 48); [BitConverter]::GetBytes([uint32]4278190080).CopyTo($buf, 52)
    [BitConverter]::GetBytes([uint32]0x73524742).CopyTo($buf, 56)
    for ($y = 0; $y -lt $H; $y++) { for ($x = 0; $x -lt $W; $x++) { $o = $hs + $y * $stride + $x * 4
      $buf[$o] = [byte]128; $buf[$o + 1] = [byte](255 * $y / $H); $buf[$o + 2] = [byte](255 * $x / $W); $buf[$o + 3] = 255 } }
    # pixel inferior-izquierdo (primera fila almacenada, columna 0) = ROJO opaco
    $buf[$hs] = 0; $buf[$hs + 1] = 0; $buf[$hs + 2] = 255; $buf[$hs + 3] = 255
    [void][CB]::OpenClipboard([IntPtr]::Zero); [void][CB]::EmptyClipboard(); [void][CB]::Put(17, $buf); [void][CB]::CloseClipboard() }
  'text' { [System.Windows.Forms.Clipboard]::SetText('solo texto') }
  'clear' { [System.Windows.Forms.Clipboard]::Clear() }
}
'@
}
function Img([string]$mode, [int]$w = 200, [int]$h = 120) { & powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -File $ImgPs -Mode $mode -W $w -H $h | Out-Null; Start-Sleep -Milliseconds 500 }
function Capturas($dir) { @(Get-ChildItem -LiteralPath $dir -Filter 'captura-*.png' -ErrorAction SilentlyContinue | Sort-Object Name | ForEach-Object { $_.Name }) }
function WCapturas($dir) { @((Wsl "ls -1 '$dir' | grep '^captura-.*png$'") -split "`n" | Where-Object { $_ }) }
$Scratch = Split-Path $Root -Leaf
function LocalCopy($c, $dir, $name) {
  if ($c.name -eq 'W') { return (Join-Path $dir $name) }
  Wsl "cp '$dir/$name' '/mnt/c/Users/angel/dev/$Scratch/w_$name'" | Out-Null
  Join-Path $Root "w_$name"
}
function PngCheck($path, $label, $dim, $redBL) {
  $bytes = [IO.File]::ReadAllBytes($path); $sig = ($bytes[0..7] | ForEach-Object { '{0:X2}' -f $_ }) -join ''
  Check "$label firma PNG" ($sig -eq '89504E470D0A1A0A') $sig
  $i = [System.Drawing.Image]::FromFile($path); $d = "$($i.Width)x$($i.Height)"
  $px = $i.GetPixel(0, $i.Height - 1); $i.Dispose()
  Check "$label dimensiones $dim y abre con System.Drawing" ($d -eq $dim) $d
  if ($redBL) { Check "$label pixel inferior-izquierdo rojo (orden de filas y canales)" ($px.R -eq 255 -and $px.G -eq 0 -and $px.B -eq 0) "$($px.R),$($px.G),$($px.B)" }
}

$W = @{ name = 'W'; tab = @(132, 52); root = "$Root\ProyW" }
$L = @{ name = 'L'; tab = @(255, 52); root = '/tmp/dev59/proj' }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state", "$Root\local", $Out, "$Root\ProyW\dir1" -Force | Out-Null
[IO.File]::WriteAllText("$Root\ProyW\a.txt", "A`n")
Wsl "rm -rf /tmp/dev59/proj; mkdir -p /tmp/dev59/proj/dir1; printf 'LA\n' > /tmp/dev59/proj/la.txt" | Out-Null
[IO.File]::WriteAllText("$Root\state\config.toml", "cmd = `"bash`"`nsocket = `"$Sock`"")
Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
Write-Helpers
$app = $null
try {
  $app = Start-App @($W.root, $L.root)
  $h = $app.h
  Shot $app.p 'inicio'
  foreach ($c in @($W, $L)) {
    $n0 = $c.name
    Click $h $c.tab[0] $c.tab[1] 'l' 1200
    $fileRow = 520   # zona vacia del arbol (destino = raiz): clicar un archivo lo abriria y el foco iria al editor (FR-38)
    $list = { if ($c.name -eq 'W') { Capturas $c.root } else { WCapturas $c.root } }
    # 1) SetImage + Ctrl+V con un archivo seleccionado (destino = su carpeta)
    Img 'setimage'; Shot $app.p "$n0-0-antes"; Click $h $TX $fileRow 'l' 500; Shot $app.p "$n0-0-clic"; $m = Mark; Key 'ctrl+v' 1500
    Wait-Log 'imagen guardada' 8 $m | Out-Null; Start-Sleep -Milliseconds 800
    $f = @(& $list); Check "$n0 SetImage + Ctrl+V crea 1 captura" ($f.Count -eq 1) ($f -join ',')
    $first = $null
    if ($f.Count -ge 1) {
      $first = $f[0]; Check "$n0 nombre captura-YYYY-MM-DD-HHMMSS.png" ($first -match '^captura-\d{4}-\d{2}-\d{2}-\d{6}\.png$') $first
      PngCheck (LocalCopy $c $c.root $first) "$n0 SetImage" '200x120' $false
    }
    Shot $app.p "$n0-1-ctrlv"
    # 2) DIBV5 con alfa + menu contextual Pegar (entrada 2): 2.a captura, sin pisar la 1.a
    Img 'dibv5' 64 48; Start-Sleep -Milliseconds 1100
    $m = Mark; Click $h $TX $fileRow 'r' 600; Shot $app.p "$n0-2-menu"; Click $h ($TX + 40) ($fileRow + 28 * 0 + 14) 'l' 1500
    Wait-Log 'imagen guardada' 8 $m | Out-Null; Start-Sleep -Milliseconds 800
    $f = @(& $list); Check "$n0 DIBV5 + menu Pegar crea la 2.a captura sin pisar la 1.a" ($f.Count -eq 2) ($f -join ',')
    $new = $f | Where-Object { $_ -ne $first } | Select-Object -First 1
    if ($new) { PngCheck (LocalCopy $c $c.root $new) "$n0 DIBV5" '64x48' $true }
    # 3) PNG registrado (bytes ya PNG) sobre la carpeta dir1 (carpeta seleccionada = destino)
    Img 'png' 80 40; Click $h $TX (RowY 0) 'l' 400; $m = Mark; Key 'ctrl+v' 1500
    Wait-Log 'imagen guardada' 8 $m | Out-Null; Start-Sleep -Milliseconds 800
    $dd = @(if ($c.name -eq 'W') { Capturas "$($c.root)\dir1" } else { WCapturas "$($c.root)/dir1" })
    Check "$n0 PNG registrado + Ctrl+V sobre carpeta crea la captura DENTRO de ella" ($dd.Count -eq 1) ($dd -join ',')
    if ($dd.Count -ge 1) { $dir1 = if ($c.name -eq 'W') { "$($c.root)\dir1" } else { "$($c.root)/dir1" }; PngCheck (LocalCopy $c $dir1 $dd[0]) "$n0 PNG" '80x40' $false }
    Shot $app.p "$n0-3-carpeta"
    # 4) texto solo y vacio: aviso, sin bloqueo
    Img 'text'; Click $h $TX $fileRow 'l' 500; $m = Mark; Key 'ctrl+v' 800
    $l = Since $m; Check "$n0 portapapeles solo con texto: aviso (log)" ($l -match 'arbol-ops: .*(vac|formato)') $l
    Shot $app.p "$n0-4-aviso"
    Img 'clear'; $m = Mark; Key 'ctrl+v' 800
    $l = Since $m; Check "$n0 portapapeles vacio: aviso (log)" ($l -match 'arbol-ops: .*(vac|formato)') $l
    Check "$n0 la app sigue viva" (-not $app.p.HasExited)
  }
} finally {
  Img 'clear'
  if ($app) { Stop-App $app }
}
Write-Host "FALLOS: $fails"
