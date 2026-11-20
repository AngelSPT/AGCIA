<#
 gate20.ps1 - e2e de la story 20 (paleta a Ctrl+Shift+P, Ctrl+P a readline, teclas muertas en la paleta, fuzzy sin acentos, treeopen)
 con la app REAL (build con --features test-hooks). Estado propio: AGM_STATE_DIR y LOCALAPPDATA = <Dir>, socket tmux <Socket>* (prefijo dev20),
 carpetas /tmp/<Socket>*. Nunca toca otros sockets (agm, alicia...). Solo mata por PID exacto lo que lanza.
 Escenarios (-Scenario hooks|kbd|viewer|click|all):
   hooks : sin teclado: `cancion`/`canci(o con acento)n` encuentran ambos archivos, `ime:` (WM_CHAR/IME simulado) con la paleta abierta llega a la
           paleta y NO al terminal, treeopen de una subcarpeta sin expandir, al cerrar la paleta el texto vuelve al terminal.
   kbd   : teclado REAL (SendInput por scancode) con las distribuciones 040A y 080A cargadas solo en la ventana de la app: Ctrl+P en el terminal
           llega a readline (historial), Ctrl+Shift+P abre la paleta, teclas muertas dentro de la paleta (acento+a, dieresis+u, circunflejo+e),
           nada llega al terminal (capture-pane), Esc devuelve el teclado. Comprueba escritorio desbloqueado y libre y aborta si el primer plano cambia.
    click : (fix 20b) clic real en arbol/visor con la paleta abierta la cierra y libera el gate; clic dentro de la caja no; Esc devuelve el foco previo
           (visor); Enter con resultado abre el archivo y enfoca el visor.
 Uso: .\gate20.ps1 -Exe C:\...\agcia.exe [-Scenario all] [-Socket dev20e] [-Dir C:\Users\angel\dev\dev20-e2e]
#>

param([Parameter(Mandatory)][string]$Exe, [string]$Scenario = 'all', [string]$Socket = 'dev20e', [string]$Dir = 'C:\Users\angel\dev\dev20-e2e', [int]$MinIdleSec = 4, [switch]$NoCleanup, [switch]$PreCopy)
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8   # wsl.exe/capture-pane en UTF-8: las comprobaciones de acentos dependen de ello
. "$PSScriptRoot\focus.ps1"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class G20 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern IntPtr LoadKeyboardLayout(string k, uint f);
  [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint tid);
  public static uint WinTid(IntPtr h) { uint p; return GetWindowThreadProcessId(h, out p); }
  public static void Ex(ushort sc, bool ext, bool up) { Send(sc, 8u | (up ? 2u : 0u) | (ext ? 1u : 0u)); }
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint fl, uint dx, uint dy, uint d, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  public static uint FgPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  static void Send(ushort sc, uint fl) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = fl; SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static void Sc(ushort sc, bool up) { Send(sc, 8u | (up ? 2u : 0u)); }
  public static long IdleMs() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return GetTickCount() - l.t; }
}
'@
$fails = 0
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }
function Ok($m) { Write-Host "ok:   $m" }
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
$log = "$Dir\la\agm\logs\agm.log"
$sc = @{ q=0x10;w=0x11;e=0x12;r=0x13;t=0x14;y=0x15;u=0x16;i=0x17;o=0x18;p=0x19;a=0x1E;s=0x1F;d=0x20;f=0x21;g=0x22;h=0x23;j=0x24;k=0x25;l=0x26;z=0x2C;x=0x2D;c=0x2E;v=0x2F;b=0x30;n=0x31;m=0x32 }
function Tap([int]$code, [int[]]$mods = @(), [switch]$ext) {
  foreach ($m in $mods) { [G20]::Sc($m, $false); Start-Sleep -Milliseconds 20 }
  [G20]::Ex($code, [bool]$ext, $false); Start-Sleep -Milliseconds 30; [G20]::Ex($code, [bool]$ext, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [G20]::Sc($m, $true); Start-Sleep -Milliseconds 20 }
  Start-Sleep -Milliseconds 90
}
function TypeWord([string]$w) { foreach ($ch in $w.ToCharArray()) { Tap $sc[[string]$ch] } }
function Tmux($a) { Wsl "tmux -L $Socket $a 2>&1" }
function Sessions { @((Tmux "list-sessions -F '#{session_name}'") -split "`n" | Where-Object { $_ -match '^[A-Za-z0-9_-]+$' } | Sort-Object) }
function PanePids { (Tmux "list-panes -a -F '#{session_name}=#{pane_pid}'") -split "`n" | Where-Object { $_ -match '=' } | Sort-Object }
function Alive([string]$procId) { (Wsl "[ -d /proc/$procId ] && echo y || echo n") -eq 'y' }
function Capture([string]$sess) { Tmux "capture-pane -p -J -t '=${sess}:'" }
function Mode([string]$sess) { (Tmux "display-message -p -t '=${sess}:' '#{pane_in_mode}'").Trim() }
function Pane-Json($id, $sess) { "{`"id`":$id,`"session`":`"$sess`",`"kind`":`"bash`"}" }
function Leaf($id) { "{`"t`":`"leaf`",`"id`":$id}" }
# Layout en cadena horizontal de n paneles (ratio 0,5 entre el primero y el resto)
function Chain($ids) { if ($ids.Count -eq 1) { return (Leaf $ids[0]) }; $rest = Chain @($ids[1..($ids.Count - 1)]); "{`"t`":`"split`",`"axis`":`"h`",`"ratio`":500000,`"a`":$(Leaf $ids[0]),`"b`":$rest}" }
function Tab-Json($name, $n) {
  $ids = 0..($n - 1); $panes = ($ids | ForEach-Object { Pane-Json $_ "$name-$_" }) -join ','
  "{`"project`":`"$name`",`"cwd`":`"/tmp/$Socket/$name`",`"origin`":`"/tmp/$Socket/$name`",`"session`":`"$name-0`",`"cmd`":`"bash`",`"layout`":{`"root`":$(Chain $ids),`"focus`":0,`"next`":$n,`"panes`":[$panes]}}"
}
function Prep([string[]]$tabs) {   # tabs = "nombre:npaneles"
  Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket; mkdir -p /tmp/$Socket" | Out-Null
  Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Force "$Dir\la" | Out-Null
  $tj = @(); foreach ($t in $tabs) { $nm, $n = $t -split ':'; Wsl "mkdir -p /tmp/$Socket/$nm && touch /tmp/$Socket/$nm/f1.txt /tmp/$Socket/$nm/f2.txt" | Out-Null; $tj += (Tab-Json $nm ([int]$n)) }
  $st = "{`"version`":3,`"socket`":`"$Socket`",`"tabs`":[$($tj -join ',')],`"active`":0}"
  [IO.File]::WriteAllText("$Dir\state.json", $st, (New-Object Text.UTF8Encoding $false))
}
$apps = @()
function Run-App([hashtable]$env2 = @{}) {
  $env:AGM_STATE_DIR = $Dir; $env:LOCALAPPDATA = "$Dir\la"
  foreach ($k in $env2.Keys) { Set-Item "env:$k" $env2[$k] }
  $p = Start-Process $Exe -PassThru
  foreach ($k in $env2.Keys) { Remove-Item "env:$k" -ErrorAction SilentlyContinue }
  $script:apps += $p; return $p
}
function Close-App($p) {   # WM_CLOSE (cerrar la VENTANA); si no sale, se mata ese PID exacto
  $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero) { [void][G20]::PostMessage($p.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
  [void]$p.WaitForExit(8000)
  if (-not $p.HasExited) { Write-Host "AVISO: no salio con WM_CLOSE; se mata el PID $($p.Id)"; Stop-Process -Id $p.Id -Force }
}
function Wait-Until([scriptblock]$cond, [int]$sec, [string]$what) {
  $dl = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $dl) { if (& $cond) { return $true }; Start-Sleep -Milliseconds 200 }; Write-Host "timeout esperando: $what"; return $false
}
function LogText { (Get-Content $log -Encoding UTF8 -ErrorAction SilentlyContinue) -join "`n" }
function Desk-Check {
  $locked = [bool](Get-Process LogonUI -ErrorAction SilentlyContinue); $idle = [G20]::IdleMs() / 1000
  if ($locked) { throw "escritorio BLOQUEADO (LogonUI): no se inyecta nada" }
  if ($idle -lt $MinIdleSec) { throw "el usuario esta usando el equipo (idle $([math]::Round($idle,1)) s < $MinIdleSec s): no se inyecta nada" }
  Write-Host ("escritorio libre: desbloqueado, idle {0:N0} s, primer plano: {1}" -f $idle, [FG]::Describe([FG]::GetForegroundWindow()))
}
function Cleanup {
  foreach ($p in $script:apps) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } }
  if (-not $NoCleanup) { Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket" | Out-Null; Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue }
}


function Palog { @((LogText) -split "`n" | Where-Object { $_ -match 'paleta:' }) }
function Pal-Count([string]$pat) { @(Palog | Where-Object { $_ -match $pat }).Count }
function Mk-Files([string]$nm) {   # canci?n.rs (o con acento, UTF-8 por octal), cancion.rs y un archivo en una subcarpeta sin expandir
  Wsl ('cd /tmp/' + $Socket + '/' + $nm + ' && touch canci$(printf ''\303\263'')n.rs cancion.rs && mkdir -p sub/hondo && touch sub/hondo/profundo.txt') | Out-Null
}
$aa = [string][char]0xE1; $uu = [string][char]0xFC; $ee = [string][char]0xEA; $oo = [string][char]0xF3

# ------------------------------------------------------------------------------------------------ hooks
function Test-Hooks {
  Write-Host "== hooks: fuzzy con acentos, texto IME desviado a la paleta, treeopen =="
  Prep @('dev20eh:1'); Mk-Files 'dev20eh'
  $steps = "palette:cancion,palettedrop,palette:canci${oo}n,palettedrop,palette:,ime:${aa}${uu}z,gate,ime:blk20,gate,palettedrop,ime:aft20,treeopen:sub/hondo/profundo.txt"
  $p = Run-App @{ AGM_TEST_SCRIPT = $steps; AGM_TEST_STEP_MS = '1500' }
  $n = ($steps -split ',').Count
  Wait-Until { (@((LogText) -split "`n" | Where-Object { $_ -match 'arbol: abrir.*profundo' })).Count -ge 1 } (12 + 2 * $n) 'script completo' | Out-Null
  Start-Sleep -Seconds 1
  $pl = Palog; $pl | ForEach-Object { Write-Host "  $_" }
  $g = @((LogText) -split "`n" | Where-Object { $_ -match 'gate: bloqueado' } | ForEach-Object { ($_ -replace '^.*gate: ', '') })
  $g | ForEach-Object { Write-Host "  gate: $_" }
  if (@($pl | Where-Object { $_ -match "'cancion' -> 2 resultados" }).Count -ge 1) { Ok "consulta 'cancion' encuentra canci${oo}n.rs y cancion.rs (2 resultados)" } else { Fail "'cancion' no dio 2 resultados" }
  if (@($pl | Where-Object { $_ -match "'canci${oo}n' -> 2 resultados" }).Count -ge 1) { Ok "consulta con acento tambien da 2 resultados" } else { Fail "'canci${oo}n' no dio 2 resultados" }
  if (@($g | Where-Object { $_ -match "consulta=`"${aa}${uu}z`"" }).Count -ge 1) { Ok "texto IME (${aa}${uu}z) con la paleta abierta llega a la paleta" } else { Fail 'el texto IME no llego a la consulta de la paleta' }
  if (@($g | Where-Object { $_ -match "consulta=`"${aa}${uu}zblk20`"" }).Count -ge 1) { Ok 'un segundo texto IME se acumula en la consulta' } else { Fail 'no se acumula el segundo texto IME' }
  $c = Capture 'dev20eh-0'
  if ($c -notmatch 'blk20' -and $c -notmatch "${aa}${uu}z") { Ok 'con la paleta abierta NADA del texto IME llego al terminal (capture-pane)' } else { Fail 'FUGA: texto de la paleta en el terminal' }
  if ($c -match 'aft20') { Ok 'tras cerrar la paleta el texto vuelve al terminal' } else { Fail 'aft20 no llego tras cerrar' }
  if ((LogText) -match 'arbol: abrir .*sub/hondo/profundo.txt') { Ok 'treeopen abre un archivo de una subcarpeta sin expandir' } else { Fail 'treeopen de subcarpeta no abrio' }
  Close-App $p
}

# ------------------------------------------------------------------------------------------------ kbd
# tecla muerta: (scancode, modificadores) por distribucion; en 080A el circunflejo es AltGr+{ (0x28)
$LY = @{ '040A' = @{ acute = @(0x28, @()); diaer = @(0x28, @(0x2A)); circ = @(0x1A, @(0x2A)) }
         '080A' = @{ acute = @(0x1A, @()); diaer = @(0x1A, @(0x2A)); circ = @(0x28, 'altgr') } }
function Kbd-Layout([string]$lay) {
  $tid = [G20]::WinTid($script:hwnd)
  $l = [G20]::LoadKeyboardLayout("0000$lay", 0)
  [void][G20]::PostMessage($script:hwnd, 0x50, [IntPtr]::Zero, $l); Start-Sleep -Milliseconds 600
  $cur = [G20]::GetKeyboardLayout($tid).ToInt64() -band 0xFFFF
  if ($cur -ne [Convert]::ToInt32($lay, 16)) { throw "no se pudo activar la distribucion $lay en la ventana (activa 0x$('{0:X}' -f $cur))" }
}
function AltGr([int]$code) {
  [G20]::Ex(0x1D, $false, $false); Start-Sleep -Milliseconds 20; [G20]::Ex(0x38, $true, $false); Start-Sleep -Milliseconds 20
  [G20]::Ex($code, $false, $false); Start-Sleep -Milliseconds 30; [G20]::Ex($code, $false, $true); Start-Sleep -Milliseconds 20
  [G20]::Ex(0x38, $true, $true); Start-Sleep -Milliseconds 20; [G20]::Ex(0x1D, $false, $true); Start-Sleep -Milliseconds 120
}
function Dead([string]$lay, [string]$kind, [int]$then) {
  $d = $LY[$lay][$kind]
  if ($d[1] -is [string]) {   # AltGr = LCtrl + RAlt (extendida)
    [G20]::Ex(0x1D, $false, $false); Start-Sleep -Milliseconds 20; [G20]::Ex(0x38, $true, $false); Start-Sleep -Milliseconds 20
    [G20]::Ex($d[0], $false, $false); Start-Sleep -Milliseconds 30; [G20]::Ex($d[0], $false, $true); Start-Sleep -Milliseconds 20
    [G20]::Ex(0x38, $true, $true); Start-Sleep -Milliseconds 20; [G20]::Ex(0x1D, $false, $true); Start-Sleep -Milliseconds 120
  } else { Tap $d[0] -mods @($d[1]) }
  Tap $then
}
function Test-Kbd {
  Write-Host "== kbd (teclado real): Ctrl+P a readline, Ctrl+Shift+P abre, teclas muertas en la paleta =="
  Desk-Check
  Prep @('dev20ek:1'); Mk-Files 'dev20ek'
  $p = Run-App @{}
  if (-not (Wait-Until { (Sessions).Count -ge 1 } 15 'sesion')) { Fail 'sin sesion'; return }
  Start-Sleep -Seconds 6
  $script:hwnd = Get-AppWindow $p; Set-AppForeground $script:hwnd; Start-Sleep -Milliseconds 500
  $tid = [G20]::WinTid($script:hwnd); $orig = [G20]::GetKeyboardLayout($tid)
  function GuardFg { if ([G20]::FgPid() -ne $p.Id) { throw "el primer plano cambio ($([FG]::Describe([FG]::GetForegroundWindow()))); se aborta sin inyectar" } }
  try {
    foreach ($lay in '040A', '080A') {
      Write-Host "-- distribucion $lay --"
      Kbd-Layout $lay; GuardFg
      Tap 0x1C; Start-Sleep -Milliseconds 300
      # 1) Ctrl+P con el foco en el terminal: readline recibe ^P (historial)
      $tag = if ($lay -eq '040A') { 'histmarkuno' } else { 'histmarkdos' }
      TypeWord $tag; Tap 0x1C; Start-Sleep -Milliseconds 600      # falla como comando y queda en el historial
      GuardFg; $before = Pal-Count 'abierta'
      Tap 0x19 -mods @(0x1D); Start-Sleep -Milliseconds 700
      $c = Capture 'dev20ek-0'
      $last = (($c -split "`n") | Where-Object { $_.Trim() -ne '' } | Select-Object -Last 1)
      if ((Pal-Count 'abierta') -eq $before -and $last -match $tag) { Ok "Ctrl+P con el foco en el terminal: la paleta NO se abre y readline recupera el historial ('$($last.Trim())')" } else { Fail "Ctrl+P en el terminal: abiertas=$((Pal-Count 'abierta') - $before) ultima linea='$last'" }
      Tap 0x2E -mods @(0x1D); Start-Sleep -Milliseconds 300   # Ctrl+C limpia la linea
      # Ctrl+P llega TAL CUAL a la aplicacion del terminal (claude lo recibe igual): `cat -v` muestra los bytes recibidos
      TypeWord 'cat'; Tap 0x39; Tap 0x35; Tap $sc['v']; Tap 0x1C; Start-Sleep -Milliseconds 600   # 0x35 = '-' en las distribuciones es-ES y es-LA
      GuardFg; Tap 0x19 -mods @(0x1D); Start-Sleep -Milliseconds 500; Tap 0x19 -mods @(0x1D); Start-Sleep -Milliseconds 500
      $c = Capture 'dev20ek-0'
      if ($c -match '\^P\^P') { Ok 'Ctrl+P llega como ^P a la aplicacion que corre en el terminal (cat -v: ^P^P)' } else { Fail "Ctrl+P no llego como ^P: $c" }
      Tap 0x2E -mods @(0x1D); Start-Sleep -Milliseconds 400
      # 2) Ctrl+Shift+P abre la paleta; teclas muertas dentro
      GuardFg; $b2 = Pal-Count 'abierta'
      Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 800
      if ((Pal-Count 'abierta') -eq $b2 + 1) { Ok 'Ctrl+Shift+P abre la paleta desde el terminal' } else { Fail 'Ctrl+Shift+P no abrio la paleta' }
      GuardFg
      Dead $lay 'acute' $sc['a']; Dead $lay 'diaer' $sc['u']; Dead $lay 'circ' $sc['e']
      Start-Sleep -Milliseconds 800
      $expect = "${aa}${uu}${ee}"
      $pl = @(Palog | Where-Object { $_ -match "->" } | Select-Object -Last 3); $pl | ForEach-Object { Write-Host "  $_" }
      if (@($pl | Where-Object { $_ -match "'$expect'" }).Count -ge 1) { Ok "teclas muertas en la paleta ($lay): acento+a, dieresis+u, circunflejo+e -> '$expect'" } else { Fail "la consulta de la paleta no es '$expect' ($lay)" }
      $c = Capture 'dev20ek-0'
      if ($c -notmatch "[${aa}${uu}${ee}]") { Ok 'nada de lo tecleado en la paleta llego al terminal (capture-pane)' } else { Fail 'FUGA: caracteres de la paleta en el terminal' }
      # AltGr: @ { } y ~ (en 040A ~ es AltGr+4 muerta y luego n -> n con tilde; en 080A ~ es AltGr+tecla +)
      GuardFg; $cnt0 = ([regex]::Matches((Capture 'dev20ek-0'), '[@{}]')).Count
      if ($lay -eq '040A') { AltGr 0x03; AltGr 0x28; AltGr 0x2B; AltGr 0x05; Tap $sc['n']; $ex2 = "${expect}@{}$([char]0xF1)" }
      else { AltGr 0x10; Tap 0x28; Tap 0x2B; AltGr 0x1B; $ex2 = "${expect}@{}~" }
      Start-Sleep -Milliseconds 800
      $pl = @(Palog | Where-Object { $_ -match "->" } | Select-Object -Last 1)
      if ($pl -match [regex]::Escape("'$ex2'")) { Ok "AltGr en la paleta ($lay): '$ex2'" } else { Fail "AltGr en la paleta: esperado '$ex2', log: $pl" }
      $c = Capture 'dev20ek-0'
      if (([regex]::Matches($c, '[@{}]')).Count -eq $cnt0 -and $c -notmatch [string][char]0xF1) { Ok 'AltGr en la paleta: nada llego al terminal' } else { Fail 'FUGA: AltGr en la paleta llego al terminal' }
      for ($i = 0; $i -lt 12; $i++) { Tap 0x0E }; Start-Sleep -Milliseconds 300
      if ($lay -eq '040A') {
        # Ctrl+P con el foco FUERA del terminal (clic en el arbol) abre la paleta; el texto sigue yendo a la paleta
        Tap 0x01; Start-Sleep -Milliseconds 400
        $r = New-Object G20+RECT; [void][G20]::GetClientRect($script:hwnd, [ref]$r)
        $o = New-Object G20+POINT; [void][G20]::ClientToScreen($script:hwnd, [ref]$o)
        $s2 = [G20]::GetDpiForWindow($script:hwnd) / 96.0
        GuardFg; [void][G20]::SetCursorPos($o.X + [int](60 * $s2), $o.Y + [int](90 * $s2)); Start-Sleep -Milliseconds 200
        [G20]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [G20]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500
        $b3 = Pal-Count 'abierta'; GuardFg
        Tap 0x19 -mods @(0x1D); Start-Sleep -Milliseconds 700
        if ((Pal-Count 'abierta') -eq $b3 + 1) { Ok 'Ctrl+P con el foco en el arbol (fuera del terminal) abre la paleta' } else { Fail 'Ctrl+P con el foco en el arbol no abrio la paleta (o el clic no enfoco el arbol)' }
        TypeWord 'cancion'; Start-Sleep -Milliseconds 800
        $pl = Palog | Where-Object { $_ -match "->" } | Select-Object -Last 1
        if ($pl -match "'cancion' -> 2 resultados") { Ok 'abierta desde el arbol, el texto llega a la paleta' } else { Fail "texto tras abrir desde el arbol: $pl" }
        if ((Capture 'dev20ek-0') -notmatch 'cancion') { Ok 'y no llega al terminal' } else { Fail 'FUGA tras abrir desde el arbol' }
        Tap 0x01; Start-Sleep -Milliseconds 400
        GuardFg; Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 600
        for ($i = 0; $i -lt 12; $i++) { Tap 0x0E }; Start-Sleep -Milliseconds 300
      }
      # fuzzy en vivo
      TypeWord 'cancion'; Start-Sleep -Milliseconds 900
      $pl = Palog | Where-Object { $_ -match "->" } | Select-Object -Last 1
      if ($pl -match "'cancion' -> 2 resultados") { Ok "tecleando 'cancion' aparecen canci${oo}n.rs y cancion.rs" } else { Fail "fuzzy en vivo: $pl" }
      Tap 0x01; Start-Sleep -Milliseconds 500
      if ((Pal-Count 'cerrada') -ge 1) { Ok 'Esc cierra la paleta' } else { Fail 'Esc no cerro la paleta' }
      # 3) tras Esc la tecla muerta vuelve a componer en el terminal
      GuardFg; Dead $lay 'acute' $sc['o']; Start-Sleep -Milliseconds 700
      $c = Capture 'dev20ek-0'
      if ($c -match $oo) { Ok "tras Esc la tecla muerta compone en el terminal (${oo})" } else { Fail 'tras Esc no compone en el terminal' }
      Tap 0x1C; Start-Sleep -Milliseconds 300
    }
  } finally {
    if ($orig -ne [IntPtr]::Zero) { [void][G20]::PostMessage($script:hwnd, 0x50, [IntPtr]::Zero, $orig); Start-Sleep -Milliseconds 300 }
  }
  Close-App $p
}

# ------------------------------------------------------------------------------------------------ viewer
function Test-Viewer {
  Write-Host "== viewer (teclado real): visor enfocado, teclas muertas no llegan a tmux; PgDn/End desplazan =="
  Desk-Check
  Prep @('dev20ev:1'); Mk-Files 'dev20ev'
  Wsl ('cd /tmp/' + $Socket + '/dev20ev && seq 1 300 | sed ''s/.*/linea & ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789 ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789 FIN&/'' > largo.txt') | Out-Null
  $p = Run-App @{ AGM_TEST_SCRIPT = 'treeopen:largo.txt'; AGM_TEST_STEP_MS = '4000' }
  if (-not (Wait-Until { (LogText) -match 'visor: .*listo para pintar' } 25 'visor abierto')) { Fail 'no abrio el visor'; return }
  Start-Sleep -Seconds 2
  $script:hwnd = Get-AppWindow $p; Set-AppForeground $script:hwnd; Start-Sleep -Milliseconds 500
  $tid = [G20]::WinTid($script:hwnd); $orig = [G20]::GetKeyboardLayout($tid)
  function GuardFg { if ([G20]::FgPid() -ne $p.Id) { throw "el primer plano cambio ($([FG]::Describe([FG]::GetForegroundWindow()))); se aborta sin inyectar" } }
  try {
    Kbd-Layout '040A'; GuardFg
    $r = New-Object G20+RECT; [void][G20]::GetClientRect($script:hwnd, [ref]$r)
    $o = New-Object G20+POINT; [void][G20]::ClientToScreen($script:hwnd, [ref]$o)
    $s2 = [G20]::GetDpiForWindow($script:hwnd) / 96.0
    $cx = [int]($r.r * 0.42); $cy = [int](200 * $s2)
    [void][G20]::SetCursorPos($o.X + $cx, $o.Y + $cy); Start-Sleep -Milliseconds 200
    [G20]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [G20]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500
    $before = Capture 'dev20ev-0'
    GuardFg
    Dead '040A' 'acute' $sc['a']; Dead '040A' 'diaer' $sc['u']; Dead '040A' 'circ' $sc['e']; TypeWord 'zzvis'
    Start-Sleep -Milliseconds 700
    $c = Capture 'dev20ev-0'
    if ($c -notmatch "[${aa}${uu}${ee}]" -and $c -notmatch 'zzvis') { Ok 'con el visor enfocado, teclas muertas y texto NO llegan al terminal/tmux (capture-pane)' } else { Fail 'FUGA: texto con el visor enfocado llego al terminal' }
    & powershell.exe -NoProfile -File "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Dir\visor-0.png" | Out-Null
    for ($i = 0; $i -lt 3; $i++) { Tap 0x51 -ext }   # AvPag (extendida)
    Tap 0x4F -ext   # Fin: desplazamiento horizontal al final
    Start-Sleep -Milliseconds 600
    & powershell.exe -NoProfile -File "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$Dir\visor-1.png" | Out-Null
    Copy-Item "$Dir\visor-*.png" 'C:\Users\angel\dev\' -Force
  } finally {
    if ($orig -ne [IntPtr]::Zero) { [void][G20]::PostMessage($script:hwnd, 0x50, [IntPtr]::Zero, $orig); Start-Sleep -Milliseconds 300 }
  }
  Close-App $p
}

# ------------------------------------------------------------------------------------------------ click (fix 20b: D1 + foco previo)
function Click($fx, $y) {   # clic real en (fraccion del ancho cliente, y en px logicos)
  $r = New-Object G20+RECT; [void][G20]::GetClientRect($script:hwnd, [ref]$r)
  $o = New-Object G20+POINT; [void][G20]::ClientToScreen($script:hwnd, [ref]$o)
  $s2 = [G20]::GetDpiForWindow($script:hwnd) / 96.0
  [void][G20]::SetCursorPos($o.X + [int]($r.r * $fx), $o.Y + [int]($y * $s2)); Start-Sleep -Milliseconds 200
  [G20]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [G20]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500
}
function Test-Click {
  Write-Host "== click (teclado/raton real): clic fuera de la paleta la cierra y libera el gate; el foco previo se restaura; Enter abre y enfoca el visor =="
  Desk-Check
  Prep @('dev20ec:1'); Mk-Files 'dev20ec'
  $p = Run-App @{ AGM_TEST_SCRIPT = 'treeopen:cancion.rs'; AGM_TEST_STEP_MS = '4000' }
  if (-not (Wait-Until { (LogText) -match 'visor: .*listo para pintar' } 25 'visor abierto')) { Fail 'no abrio el visor'; return }
  Start-Sleep -Seconds 2
  $script:hwnd = Get-AppWindow $p; Set-AppForeground $script:hwnd; Start-Sleep -Milliseconds 500
  $tid = [G20]::WinTid($script:hwnd); $orig = [G20]::GetKeyboardLayout($tid)
  function GuardFg { if ([G20]::FgPid() -ne $p.Id) { throw "el primer plano cambio ($([FG]::Describe([FG]::GetForegroundWindow()))); se aborta sin inyectar" } }
  try {
    Kbd-Layout '040A'; GuardFg
    foreach ($t in @(@('arbol', 0.03, 90), @('visor', 0.42, 200))) {
      $nom, $fx, $fy = $t
      GuardFg; $a0 = Pal-Count 'abierta'; $c0 = Pal-Count 'cerrada'
      Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 700
      if ((Pal-Count 'abierta') -eq $a0 + 1) { Ok "paleta abierta (clic en $nom a continuacion)" } else { Fail "no abrio la paleta ($nom)" }
      TypeWord 'can'; Start-Sleep -Milliseconds 500
      Click $fx $fy; GuardFg
      if ((Pal-Count 'cerrada') -eq $c0 + 1) { Ok "clic en el $nom con la paleta abierta la CIERRA" } else { Fail "el clic en el $nom no cerro la paleta" }
      TypeWord 'zzleak'; Start-Sleep -Milliseconds 400
      if ((Capture 'dev20ec-0') -notmatch 'zzleak') { Ok "tras el clic en el $nom el foco esta en el $nom (el texto no llega al terminal) y no hay fuga" } else { Fail "FUGA/foco: zzleak llego al terminal tras clic en el $nom" }
      # el gate esta libre: clic en el terminal y el texto llega
      Click 0.85 300; GuardFg; TypeWord 'back'; Tap 0x1C; Start-Sleep -Milliseconds 500
      if ((Capture 'dev20ec-0') -match 'back') { Ok "tras el clic en el $nom y volver al terminal, el teclado llega al terminal (gate libre)" } else { Fail "el teclado no volvio al terminal tras clic en el $nom" }
    }
    # clic DENTRO de la caja de la paleta: no la cierra
    GuardFg; $c0 = Pal-Count 'cerrada'; Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 700
    Click 0.5 80; GuardFg
    if ((Pal-Count 'cerrada') -eq $c0) { Ok 'clic dentro de la caja de la paleta NO la cierra' } else { Fail 'clic dentro de la paleta la cerro' }
    Tap 0x01; Start-Sleep -Milliseconds 500
    # foco previo: abierta desde el visor, Esc devuelve el foco AL VISOR (Ctrl+P a secas abre solo si el foco no esta en el terminal)
    GuardFg; Click 0.42 200; $a0 = Pal-Count 'abierta'
    Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 600; Tap 0x01; Start-Sleep -Milliseconds 600
    TypeWord 'zqvis'; Start-Sleep -Milliseconds 400; $a1 = Pal-Count 'abierta'
    Tap 0x19 -mods @(0x1D); Start-Sleep -Milliseconds 700
    if ((Capture 'dev20ec-0') -notmatch 'zqvis' -and (Pal-Count 'abierta') -eq $a1 + 1) { Ok 'abierta desde el visor, Esc devuelve el foco al visor (texto no va al terminal; Ctrl+P abre)' } else { Fail "Esc no devolvio el foco al visor (abiertas +$((Pal-Count 'abierta') - $a1); zqvis en terminal: $((Capture 'dev20ec-0') -match 'zqvis'))" }
    Tap 0x01; Start-Sleep -Milliseconds 500
    # Enter con resultado: abre el archivo y el foco pasa al visor
    GuardFg; Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 600
    TypeWord 'cancion'; Start-Sleep -Milliseconds 600; $o0 = @((LogText) -split "`n" | Where-Object { $_ -match 'arbol: abrir' }).Count; Tap 0x1C; Start-Sleep -Milliseconds 900
    if ((LogText) -match 'paleta: elegida') { Ok 'Enter elige el resultado' } else { Fail 'Enter no eligio' }
    if (@((LogText) -split "`n" | Where-Object { $_ -match 'arbol: abrir' }).Count -gt $o0) { Ok 'Enter con resultado abre el archivo' } else { Fail 'Enter no abrio el archivo' }
    TypeWord 'entvis'; Start-Sleep -Milliseconds 400; $a1 = Pal-Count 'abierta'
    Tap 0x19 -mods @(0x1D); Start-Sleep -Milliseconds 700
    if ((Capture 'dev20ec-0') -notmatch 'entvis' -and (Pal-Count 'abierta') -eq $a1 + 1) { Ok 'tras Enter con resultado el foco esta en el visor' } else { Fail 'tras Enter el foco no esta en el visor' }
    Tap 0x01; Start-Sleep -Milliseconds 500
  } finally {
    if ($orig -ne [IntPtr]::Zero) { [void][G20]::PostMessage($script:hwnd, 0x50, [IntPtr]::Zero, $orig); Start-Sleep -Milliseconds 300 }
  }
  Close-App $p
}

try {
  if ($Scenario -in 'hooks', 'all') { Test-Hooks }
  if ($Scenario -in 'kbd', 'all') { Test-Kbd }
  if ($Scenario -in 'viewer', 'all') { Test-Viewer }
  if ($Scenario -in 'click', 'all') { Test-Click }
} catch { Fail "excepcion: $($_.Exception.Message)" }
finally { Cleanup }
if ($fails -gt 0) { Write-Host "RESULTADO: $fails fallo(s)"; exit 1 } else { Write-Host 'RESULTADO: OK'; exit 0 }
