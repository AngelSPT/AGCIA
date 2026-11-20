<#
 gate19.ps1 - e2e de la story 19 (deuda UX: sesiones, modo copia, InputGate) con la app REAL (build con --features test-hooks).
 Todo con estado propio: AGM_STATE_DIR y LOCALAPPDATA = <Dir>, socket tmux <Socket>* (prefijo dev19), carpetas /tmp/<Socket>*.
 Nunca toca otros sockets (agm, alicia...). Solo mata por PID exacto lo que lanza.
 Escenarios (-Scenario close|retry|drag|gate|all):
   close : pestana con 3 paneles + pestana de control; `close:0` (gancho) con kill retrasado (AGM_TEST_KILL_DELAY_MS) -> las 3 sesiones
           siguen vivas mientras el kill esta "en vuelo", una pestana nueva de la misma carpeta NO reutiliza sus nombres, al acabar el
           kill desaparecen de `tmux list-sessions` (y sus PID de panel), la vecina sobrevive; WM_CLOSE de la ventana NO mata nada.
   retry : kill fallido anotado en <Dir>\pending-kill.json -> al arrancar se reintenta SOLO lo anotado (una sesion protegida de una pestana restaurada no se toca).
   drag  : raton REAL (SendInput): arrastre que empieza en un terminal y acaba en otro panel / barra / fuera de la ventana -> #{pane_in_mode}=0 (-Reps).
   gate  : teclado REAL con la paleta abierta (no llega al terminal; Esc/Enter lo devuelven) + ganchos (paleta destruida sin Esc, cambio de pestana).
 Las pruebas con inyeccion real comprueban antes que el escritorio esta desbloqueado y libre (sin LogonUI, sin entrada del usuario en los ultimos
 -MinIdleSec s) y abortan si el primer plano deja de ser la app (no inyectan a ciegas).
 Uso: .\gate19.ps1 -Exe C:\...\agcia.exe [-Scenario all] [-Reps 8] [-Socket dev19e] [-Dir C:\Users\angel\dev\dev19-e2e]
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Scenario = 'all', [int]$Reps = 8, [string]$Socket = 'dev19e', [string]$Dir = 'C:\Users\angel\dev\dev19-e2e', [int]$MinIdleSec = 4, [switch]$NoCleanup, [switch]$PreCopy)
$ErrorActionPreference = 'Continue'
. "$PSScriptRoot\focus.ps1"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class G19 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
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
function Tap([int]$code, [int[]]$mods = @()) {
  foreach ($m in $mods) { [G19]::Sc($m, $false); Start-Sleep -Milliseconds 20 }
  [G19]::Sc($code, $false); Start-Sleep -Milliseconds 30; [G19]::Sc($code, $true); Start-Sleep -Milliseconds 20
  [array]::Reverse($mods); foreach ($m in $mods) { [G19]::Sc($m, $true); Start-Sleep -Milliseconds 20 }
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
  $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero) { [void][G19]::PostMessage($p.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
  [void]$p.WaitForExit(8000)
  if (-not $p.HasExited) { Write-Host "AVISO: no salio con WM_CLOSE; se mata el PID $($p.Id)"; Stop-Process -Id $p.Id -Force }
}
function Wait-Until([scriptblock]$cond, [int]$sec, [string]$what) {
  $dl = (Get-Date).AddSeconds($sec); while ((Get-Date) -lt $dl) { if (& $cond) { return $true }; Start-Sleep -Milliseconds 200 }; Write-Host "timeout esperando: $what"; return $false
}
function LogText { (Get-Content $log -Encoding UTF8 -ErrorAction SilentlyContinue) -join "`n" }
function Desk-Check {
  $locked = [bool](Get-Process LogonUI -ErrorAction SilentlyContinue); $idle = [G19]::IdleMs() / 1000
  if ($locked) { throw "escritorio BLOQUEADO (LogonUI): no se inyecta nada" }
  if ($idle -lt $MinIdleSec) { throw "el usuario esta usando el equipo (idle $([math]::Round($idle,1)) s < $MinIdleSec s): no se inyecta nada" }
  Write-Host ("escritorio libre: desbloqueado, idle {0:N0} s, primer plano: {1}" -f $idle, [FG]::Describe([FG]::GetForegroundWindow()))
}
function Cleanup {
  foreach ($p in $script:apps) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } }
  if (-not $NoCleanup) { Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket" | Out-Null; Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue }
}

# ------------------------------------------------------------------------------------------------ close
function Test-Close {
  Write-Host "== close: pestana de 3 paneles + control, kill retrasado 9 s =="
  Prep @('dev19ea:3', 'dev19eb:1')
  $p = Run-App @{ AGM_TEST_SCRIPT = "close:0,open:/tmp/$Socket/dev19ea"; AGM_TEST_STEP_MS = '6000'; AGM_TEST_KILL_DELAY_MS = '9000' }
  if (-not (Wait-Until { (Sessions).Count -ge 4 } 5 '4 sesiones')) { Fail 'no hay 4 sesiones tmux antes de cerrar'; return }
  $before = Sessions; $pidsBefore = PanePids
  Write-Host "antes: $($before -join ' ')"
  $aPids = @($pidsBefore | Where-Object { $_ -like 'dev19ea-*' } | ForEach-Object { ($_ -split '=')[1] })
  if ($aPids.Count -ne 3) { Fail "se esperaban 3 PID de panel de la pestana a, hay $($aPids.Count)" }
  if (-not (Wait-Until { (LogText) -match 'pesta.a cerrada' } 15 'log pestana cerrada')) { Fail 'no se cerro la pestana'; return }
  Start-Sleep -Milliseconds 800
  $mid = Sessions
  if (@($mid | Where-Object { $_ -like 'dev19ea-*' }).Count -eq 3) { Ok 'con el kill en vuelo las 3 sesiones siguen vivas (el hilo de UI no espero y el nombre sigue ocupado)' } else { Fail "sesiones a tras cerrar (en vuelo): $($mid -join ' ')" }
  if (-not (Wait-Until { (LogText) -match 'pesta.a abierta' } 15 'log pestana abierta')) { Fail 'no se abrio la pestana nueva'; return }
  $open = (LogText) -split "`n" | Where-Object { $_ -match 'pesta.a abierta' } | Select-Object -Last 1
  Write-Host $open
  if ($open -match 'sesion=(dev19ea-\d+)') { $nn = $Matches[1]; if ($nn -in 'dev19ea-0', 'dev19ea-1', 'dev19ea-2') { Fail "la pestana nueva reutiliza $nn con el kill en vuelo" } else { Ok "pestana nueva con sesion distinta ($nn) mientras el kill esta en vuelo" } } else { Fail 'sin sesion en el log de apertura' }
  $resv = if ($open -match 'reservadas=\[(.*)\]') { $Matches[1] } else { '' }
  if (@(($resv -split ',') | Where-Object { $_ -match 'dev19ea-[012]' }).Count -eq 3) { Ok "reservadas en el log: $resv" } else { Fail "reservadas inesperadas: $open" }
  $gone = Wait-Until { @(Sessions | Where-Object { $_ -match '^dev19ea-[012]$' }).Count -eq 0 } 25 'sesiones a muertas'
  $after = Sessions; Write-Host "despues: $($after -join ' ')"
  if ($gone) { Ok 'tras el kill, `tmux list-sessions` ya no contiene ninguna de las 3 sesiones' } else { Fail "siguen vivas: $($after -join ' ')" }
  if ($after -contains 'dev19eb-0') { Ok 'la pestana de control sigue viva' } else { Fail 'murio la pestana de control' }
  Start-Sleep -Seconds 1
  $left = @($aPids | Where-Object { Alive $_ })
  if ($left.Count -eq 0) { Ok "ningun proceso de panel huerfano (PID $($aPids -join ',') muertos)" } else { Fail "procesos huerfanos: $($left -join ',')" }
  Write-Host (((LogText) -split "`n" | Where-Object { $_ -match 'kill-session' }) -join "`n")
  # cerrar la VENTANA no mata nada
  $keep = Sessions; $keepPids = PanePids
  Close-App $p
  Start-Sleep -Seconds 2
  $afterWin = Sessions; $afterPids = PanePids
  if (($keep -join ' ') -eq ($afterWin -join ' ') -and ($keepPids -join ' ') -eq ($afterPids -join ' ') -and $keep.Count -ge 2) { Ok "cerrar la ventana conserva las sesiones y sus procesos ($($afterWin -join ' '))" } else { Fail "cerrar la ventana cambio las sesiones: antes=$($keep -join ' ') despues=$($afterWin -join ' ')" }
}

# ------------------------------------------------------------------------------------------------ retry
function Test-Retry {
  Write-Host "== retry: kill fallido anotado en pending-kill.json =="
  Prep @('dev19ec:1')
  Wsl "tmux -L $Socket new -d -s dev19eorf-0 sleep 600; tmux -L $Socket new -d -s dev19eajena-0 sleep 600" | Out-Null
  # anotados: huerfana (se mata), la de la pestana restaurada dev19ec-0 (protegida, no se mata) y un nombre hostil (se ignora)
  $pend = "[{`"socket`":`"$Socket`",`"session`":`"dev19eorf-0`"},{`"socket`":`"$Socket`",`"session`":`"dev19ec-0`"},{`"socket`":`"$Socket`",`"session`":`"x;touch /tmp/$Socket/pwn`"},{`"socket`":`"otro-socket`",`"session`":`"dev19eajena-0`"}]"
  [IO.File]::WriteAllText("$Dir\pending-kill.json", $pend, (New-Object Text.UTF8Encoding $false))
  $p = Run-App @{}
  $ok = Wait-Until { @(Sessions | Where-Object { $_ -eq 'dev19eorf-0' }).Count -eq 0 } 20 'huerfana muerta'
  Start-Sleep -Seconds 2
  $s = Sessions; Write-Host "sesiones: $($s -join ' ')"
  if ($ok) { Ok 'la huerfana anotada se mato al arrancar' } else { Fail 'la huerfana sigue viva' }
  if ($s -contains 'dev19ec-0') { Ok 'la sesion de la pestana restaurada (protegida) no se toco' } else { Fail 'se mato la sesion protegida' }
  if ($s -contains 'dev19eajena-0') { Ok 'la entrada de otro socket no se ejecuto' } else { Fail 'se mato una sesion anotada para otro socket' }
  if ((Wsl "[ -e /tmp/$Socket/pwn ] && echo y || echo n") -eq 'n') { Ok 'el nombre hostil no ejecuto nada' } else { Fail 'se creo el centinela' }
  Start-Sleep -Milliseconds 500
  $f = (Get-Content "$Dir\pending-kill.json" -Raw) -replace '\s', ''
  Write-Host "pending-kill.json: $f"
  if ($f -notmatch 'dev19eorf-0' -and $f -notmatch 'dev19ec-0') { Ok 'anotaciones resueltas borradas del fichero' } else { Fail 'quedan anotaciones resueltas' }
  Close-App $p
}

# ------------------------------------------------------------------------------------------------ drag
function Test-Drag {
  Write-Host "== drag: arrastre real que empieza en un terminal y acaba fuera ($Reps reps) =="
  Desk-Check
  Prep @('dev19ed:2')
  $p = Run-App @{}
  if (-not (Wait-Until { (Sessions).Count -ge 2 } 15 '2 sesiones')) { Fail 'sin 2 sesiones'; return }
  Start-Sleep -Seconds 4
  $h = Get-AppWindow $p; Set-AppForeground $h
  Start-Sleep -Milliseconds 500
  $r = New-Object G19+RECT; [void][G19]::GetClientRect($h, [ref]$r)
  $o = New-Object G19+POINT; [void][G19]::ClientToScreen($h, [ref]$o)
  $wr = New-Object G19+RECT; [void][G19]::GetWindowRect($h, [ref]$wr)
  $dpi = [G19]::GetDpiForWindow($h); $s = $dpi / 96.0
  $W = $r.r; $H = $r.b; $sw = [G19]::GetSystemMetrics(0); $sh = [G19]::GetSystemMetrics(1)
  Write-Host ("ventana: cliente {0}x{1} en ({2},{3}) dpi={4} pantalla {5}x{6}" -f $W, $H, $o.X, $o.Y, $dpi, $sw, $sh)
  $y0 = [int](32 * $s + 0.3 * ($H - 32 * $s)); $x0 = [int]($W * 0.25)
  $targets = [ordered]@{
    'otro-panel'    = @([int]($W * 0.75), $y0)
    'barra'         = @([int]($W * 0.5), [int](16 * $s))
    'fuera-derecha' = @(($W + 70), $y0)
    'fuera-abajo'   = @($x0, ($H + 50))
  }
  # sin espacio fuera por un lado: se usa el borde izquierdo / superior
  if ($o.X + $W + 70 -ge $sw) { $targets['fuera-derecha'] = @(-60, $y0) }
  if ($o.Y + $H + 50 -ge $sh) { $targets['fuera-abajo'] = @($x0, -45) }
  $names = @($targets.Keys); $pass = 0
  for ($i = 0; $i -lt $Reps; $i++) {
    $nm = $names[$i % $names.Count]; $t = $targets[$nm]
    if ([G19]::FgPid() -ne $p.Id) { Fail "rep ${i}: el primer plano cambio ($([FG]::Describe([FG]::GetForegroundWindow()))); se aborta sin inyectar"; break }
    if ($PreCopy) { Tmux "copy-mode -t '=dev19ed-0:'" | Out-Null }
    [void][G19]::SetCursorPos($o.X + $x0, $o.Y + $y0); Start-Sleep -Milliseconds 150
    [G19]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 120
    $n = 14
    for ($k = 1; $k -le $n; $k++) {
      [void][G19]::SetCursorPos([int]($o.X + $x0 + ($t[0] - $x0) * $k / $n), [int]($o.Y + $y0 + ($t[1] - $y0) * $k / $n)); Start-Sleep -Milliseconds 18
    }
    Start-Sleep -Milliseconds 100
    [G19]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    $t0 = Get-Date
    $m = $null; $settle = $null
    while (((Get-Date) - $t0).TotalSeconds -lt 4) {
      Start-Sleep -Milliseconds 150
      $m = @((Mode 'dev19ed-0'), (Mode 'dev19ed-1'))
      if ($m[0] -eq '0' -and $m[1] -eq '0') { $settle = [int]((Get-Date) - $t0).TotalMilliseconds; break }
    }
    $final = @((Mode 'dev19ed-0'), (Mode 'dev19ed-1'))
    Start-Sleep -Milliseconds 700
    $stay = @((Mode 'dev19ed-0'), (Mode 'dev19ed-1'))
    $good = ($final -join '') -eq '00' -and ($stay -join '') -eq '00'
    if ($good) { $pass++ }
    Write-Host ("rep {0} [{1}]: pane_in_mode final={2} +0,7s={3} asentado_ms={4}" -f $i, $nm, ($final -join ','), ($stay -join ','), $settle)
  }
  if ($pass -eq $Reps) { Ok "pane_in_mode=0 en $pass/$Reps arrastres" } else { Fail "solo $pass/$Reps arrastres terminaron con pane_in_mode=0" }
  # el teclado sigue llegando al panel con foco (no quedo capturado por el modo copia)
  if ([G19]::FgPid() -eq $p.Id) {
    TypeWord 'dragkeysok'; Tap 0x1C; Start-Sleep -Milliseconds 800
    if ((Capture 'dev19ed-0') -match 'dragkeysok') { Ok 'tras los arrastres el teclado llega al shell del panel' } else { Fail 'el teclado no llego al panel tras los arrastres' }
  }
  $lg = (LogText) -split "`n" | Where-Object { $_ -match 'cancel modo copia' }
  Write-Host "log de cancelacion (nucleo): $($lg.Count) lineas"; $lg | Select-Object -First 3 | ForEach-Object { Write-Host "  $_" }
  Close-App $p
}

# ------------------------------------------------------------------------------------------------ gate
function Test-Gate {
  Write-Host "== gate (teclado real): paleta abierta no deja pasar teclas; Esc/Enter las devuelven =="
  Desk-Check
  Prep @('dev19eg:1')
  $p = Run-App @{}
  if (-not (Wait-Until { (Sessions).Count -ge 1 } 15 'sesion')) { Fail 'sin sesion'; return }
  Start-Sleep -Seconds 5
  $h = Get-AppWindow $p; Set-AppForeground $h; Start-Sleep -Milliseconds 500
  function GuardFg { if ([G19]::FgPid() -ne $p.Id) { throw "el primer plano cambio ($([FG]::Describe([FG]::GetForegroundWindow()))); se aborta sin inyectar" } }
  # 1) sin paleta: llega
  GuardFg; TypeWord 'baseok'; Start-Sleep -Milliseconds 600
  if ((Capture 'dev19eg-0') -match 'baseok') { Ok 'sin modal las teclas llegan' } else { Fail 'sin modal no llegaron las teclas' }
  Tap 0x1C -mods @(); Start-Sleep -Milliseconds 300
  # 2) paleta (Ctrl+Shift+P desde la 20) -> teclas no llegan; Esc -> vuelven
  GuardFg; Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 600
  TypeWord 'blockedesc'; Start-Sleep -Milliseconds 600
  Tap 0x01; Start-Sleep -Milliseconds 500
  TypeWord 'afteresc'; Start-Sleep -Milliseconds 600
  $c = Capture 'dev19eg-0'
  if ($c -notmatch 'blockedesc') { Ok 'con la paleta abierta no llego nada al terminal (Esc)' } else { Fail 'FUGA: el texto tecleado con la paleta abierta llego al terminal' }
  if ($c -match 'afteresc') { Ok 'tras Esc las teclas vuelven al terminal' } else { Fail 'tras Esc no llegan las teclas' }
  Tap 0x1C; Start-Sleep -Milliseconds 300
  # 3) paleta -> Enter (abre el primer resultado) -> vuelven
  GuardFg; Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 600
  TypeWord 'blockedenter'; Start-Sleep -Milliseconds 600
  Tap 0x1C; Start-Sleep -Milliseconds 900
  TypeWord 'afterenter'; Start-Sleep -Milliseconds 600
  $c = Capture 'dev19eg-0'
  if ($c -notmatch 'blockedenter') { Ok 'con la paleta abierta no llego nada al terminal (Enter)' } else { Fail 'FUGA con la paleta (Enter)' }
  if ($c -match 'afterenter') { Ok 'tras Enter las teclas vuelven al terminal' } else { Fail 'tras Enter no llegan las teclas' }
  # 4) paleta -> Ctrl+P de nuevo (cierre) -> vuelven
  Tap 0x1C; Start-Sleep -Milliseconds 300
  GuardFg; Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 600
  TypeWord 'blockedtoggle'; Start-Sleep -Milliseconds 500
  Tap 0x19 -mods @(0x1D, 0x2A); Start-Sleep -Milliseconds 500
  TypeWord 'aftertoggle'; Start-Sleep -Milliseconds 600
  $c = Capture 'dev19eg-0'
  if ($c -notmatch 'blockedtoggle' -and $c -match 'aftertoggle') { Ok 'Ctrl+P (cierre) tambien libera el gate' } else { Fail 'Ctrl+P cierre: fuga o teclas no vuelven' }
  Close-App $p
}
function Test-GateHooks {
  Write-Host "== gate (ganchos): paleta destruida sin Esc y cambio de pestana =="
  Prep @('dev19eh:1', 'dev19ei:1')
  $steps = 'palette:,gate,ime:zzblk1,palettedrop,gate,ime:zzaft2,palette:,gate,activate:1,gate,ime:zzaft3,activate:0,ime:zzaft4'
  $p = Run-App @{ AGM_TEST_SCRIPT = $steps; AGM_TEST_STEP_MS = '1500' }
  $n = ($steps -split ',').Count
  Wait-Until { (@((LogText) -split "`n" | Where-Object { $_ -match 'script: ime:zzaft4' })).Count -ge 1 } (10 + 2 * $n) 'script completo' | Out-Null
  Start-Sleep -Seconds 1
  $g = @((LogText) -split "`n" | Where-Object { $_ -match 'gate: bloqueado' } | ForEach-Object { ($_ -replace '^.*gate: ', '' -replace ' consulta=.*$', '') })   # story 20 anade ` consulta=... receptor=...`
  Write-Host ("gate log: " + ($g -join ' | '))
  $want = @('bloqueado=true paleta=true', 'bloqueado=false paleta=false', 'bloqueado=true paleta=true', 'bloqueado=false paleta=false')
  if (($g -join '|') -eq ($want -join '|')) { Ok 'estado del gate: abierta=bloqueado, destruida sin Esc=libre, cambio de pestana=libre' } else { Fail "estados del gate inesperados: $($g -join ' | ')" }
  $c0 = Capture 'dev19eh-0'; $c1 = Capture 'dev19ei-0'
  if ($c0 -notmatch 'zzblk1') { Ok 'texto entregado con la paleta abierta (IME/WM_CHAR) descartado' } else { Fail 'FUGA: zzblk1 llego al terminal' }
  if ($c0 -match 'zzaft2') { Ok 'tras destruir la paleta sin Esc el texto llega' } else { Fail 'zzaft2 no llego' }
  if ($c1 -match 'zzaft3') { Ok 'tras cambiar de pestana con la paleta abierta el texto llega al terminal de la otra' } else { Fail 'zzaft3 no llego' }
  if ($c0 -match 'zzaft4') { Ok 'y al volver' } else { Fail 'zzaft4 no llego' }
  Close-App $p
}

try {
  if ($Scenario -in 'close', 'all') { Test-Close }
  if ($Scenario -in 'retry', 'all') { Test-Retry }
  if ($Scenario -in 'gate', 'all') { Test-GateHooks }
  if ($Scenario -in 'drag', 'all') { Test-Drag }
  if ($Scenario -in 'gate', 'all') { Test-Gate }
} catch { Fail "excepcion: $($_.Exception.Message)" }
finally { Cleanup }
if ($fails -gt 0) { Write-Host "RESULTADO: $fails fallo(s)"; exit 1 } else { Write-Host 'RESULTADO: OK'; exit 0 }
