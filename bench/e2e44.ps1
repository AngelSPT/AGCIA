<#
 e2e44.ps1 - e2e de la story 44 (menú «Archivo») con ratón y teclado REALES sobre el build `--features test-hooks`.
 Estado aislado (-Root), socket tmux propio dev44e, carpetas de prueba; no toca estado ni sockets reales.
   .\e2e44.ps1 -Exe <agcia.exe> -Root <dir> -Out <dir de capturas>
 Escenarios: A clic/teclado/cierre · B Alt+F en terminal (readline) y fuera (menú) · C filas (abrir/enfocar sin duplicar,
 ★, ×, inexistente atenuada) · D «Abrir carpeta…» (selector nativo: cancelar y elegir) · E barra de título (arrastre, doble clic,
 botones) · F paleta `>` · G persistencia y flush al cerrar.
 Coordenadas = píxeles físicos relativos a la esquina de la ventana (misma convención que bench/qa41-click.ps1).
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out, [string]$Only = '')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class In44 {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte sc, uint fl, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  // Ventanas de diálogo (#32770) visibles del proceso: "hwnd|titulo"
  public static List<string> Dialogs(uint pid) {
    var l = new List<string>();
    EnumWindows((h, _) => { if (IsWindowVisible(h)) { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) { var c = new StringBuilder(256); GetClassName(h, c, 256); if (c.ToString() == "#32770") { var t = new StringBuilder(256); GetWindowText(h, t, 256); l.Add(h.ToInt64() + "|" + t); } } } return true; }, IntPtr.Zero);
    return l;
  }
}
'@
[void][In44]::SetProcessDPIAware()
$Sock = 'dev44e'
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
function Rect($h) { $r = New-Object In44+R; [void][In44]::GetWindowRect($h, [ref]$r); $r }
function Click($h, [int]$x, [int]$y, [int]$times = 1) {
  $r = Rect $h
  [void][In44]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 250
  for ($i = 0; $i -lt $times; $i++) { [In44]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [In44]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
  Start-Sleep -Milliseconds 400
}
function Move($h, [int]$x, [int]$y) { $r = Rect $h; [void][In44]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 300 }
$VK = @{ ctrl = 0x11; shift = 0x10; alt = 0x12; esc = 0x1B; enter = 0x0D; down = 0x28; up = 0x26; home = 0x24; end = 0x23; space = 0x20; delete = 0x2E; tab = 0x09; f4 = 0x73 }
function Vk($k) { if ($VK.ContainsKey($k)) { [byte]$VK[$k] } else { [byte][char]$k.ToUpper() } }
# Pulsación real: Key 'ctrl+shift+o', Key 'esc', Key 'alt+f'
function Key([string]$chord, [int]$waitMs = 500) {
  $ks = $chord.Split('+') | ForEach-Object { Vk $_ }
  foreach ($k in $ks) { [In44]::keybd_event($k, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
  Start-Sleep -Milliseconds 60
  for ($i = $ks.Count - 1; $i -ge 0; $i--) { [In44]::keybd_event($ks[$i], 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
  Start-Sleep -Milliseconds $waitMs
}
function Shot($p, $n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$n.png") | Out-Null }
function Pane($sess) { Wsl "tmux -L $Sock capture-pane -p -t $sess 2>/dev/null | sed -e 's/[[:space:]]*$//' | grep -v '^$' | tail -30" }
function Sessions { Wsl "tmux -L $Sock list-sessions -F '#{session_name}' 2>/dev/null" }
function Prep {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory "$Root\state", "$Root\local", "$Root\Proy", "$Root\FavA", "$Root\RecB", "$Root\Pick", $Out -Force | Out-Null
  Set-Content "$Root\Proy\README.md" "hola" -Encoding ASCII
  Set-Content "$Root\state\config.toml" "cmd = `"bash`"`nsocket = `"$Sock`"" -Encoding ASCII
  Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
}
function Start-App([string[]]$more = @(), $folders = $null, [switch]$NoOpen) {
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
  Remove-Item env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
  if ($folders) { [IO.File]::WriteAllText("$Root\state\folders.json", $folders) }
  Remove-Item $LogPath -ErrorAction SilentlyContinue
  $args0 = if ($NoOpen) { @() + $more } else { @('--open', "$Root\Proy") + $more }
  $p = if ($args0.Count) { Start-Process -FilePath $Exe -ArgumentList $args0 -PassThru } else { Start-Process -FilePath $Exe -PassThru }
  Start-Sleep -Seconds 8
  $h = Get-AppWindow $p; Set-AppForeground $h
  [void][In44]::SetWindowPos($h, [IntPtr]::Zero, 100, 60, 1216, 808, 4)
  Start-Sleep -Milliseconds 800
  @{ p = $p; h = $h }
}
function Stop-App($a) { if ($a -and $a.p -and -not $a.p.HasExited) { Stop-Process -Id $a.p.Id -Force -ErrorAction SilentlyContinue }; Start-Sleep -Seconds 1 }
function Book { Get-Content "$Root\state\folders.json" -Raw | ConvertFrom-Json }
function J($o) { $o | ConvertTo-Json -Compress -Depth 5 }
function Json-Escape([string]$s) { $s.Replace('\', '\\') }

# Coordenadas medidas en capturas de 1216x808 a escala 100 % (A1-menu-abierto.png): filas de 28 px bajo la barra de 32 px.
$ARCHIVO = @(90, 16)   # botón «Archivo» (tras la marca <A>)
function RowY([int]$i) { 31 + 28 * $i + 14 }
$STAR_R = 384; $STAR_FAV = 416; $X_R = 415   # columnas de ★/☆ (reciente / favorita) y «×»
function Folders-Json { if (Test-Path "$Root\state\folders.json") { Book } else { $null } }
function Tabs-Count { @((Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json).tabs).Count }
function Active-Origin { $s = Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json; $s.tabs[$s.active].origin }
Add-Type -AssemblyName System.Windows.Forms
function Typ([string]$text) { [System.Windows.Forms.SendKeys]::SendWait(($text -replace '([+^%~(){}\[\]])', '{$1}')); Start-Sleep -Milliseconds 400 }

try {
  Prep
  $fav = Json-Escape "$Root\FavA"; $recB = Json-Escape "$Root\RecB"; $gone = Json-Escape "$Root\NoExiste"
  $seed = '{"version":1,"favorites":[{"path":"' + $fav + '"}],"recents":[{"path":"' + $recB + '","at_ms":3},{"path":"' + $gone + '","at_ms":2}]}'
  $a = Start-App @() $seed
  $h = $a.h; $p = $a.p
  Check 'la ventana tiene el foco de primer plano' ([FG]::GetForegroundWindow() -eq $h)
  Shot $p '00-base'
  # D4 (QA 43): `--open` en sesión persistente alimenta recientes (la más reciente = la carpeta de la CLI)
  $b0 = Book
  Check 'D4 --open persistente: «Proy» encabeza los recientes' ($b0.recents[0].path.ToLower() -eq "$Root\Proy".ToLower()) (J $b0.recents)
  # ---------------- A: abrir/cerrar
  if (-not $Only -or $Only -match 'A') {
    Write-Host '== A: clic / Ctrl+Shift+O / Esc / clic fuera =='
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]
    Check 'A1 clic en «Archivo» abre el menú' (Wait-Log 'menu archivo: abierto' 4 $m)
    Shot $p 'A1-menu-abierto'
    $m = Mark; Key 'esc'
    Check 'A2 Esc cierra' (Wait-Log 'menu archivo: cerrado' 4 $m)
    $m = Mark; Key 'ctrl+shift+o'
    Check 'A3 Ctrl+Shift+O abre' (Wait-Log 'menu archivo: abierto' 4 $m)
    # con el menú abierto el texto NO llega al terminal (gate cerrado, teclas consumidas)
    Typ 'zzqq'
    $m = Mark; Key 'ctrl+shift+o'
    Check 'A4 Ctrl+Shift+O otra vez cierra' (Wait-Log 'menu archivo: cerrado' 4 $m)
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]; [void](Wait-Log 'abierto' 3 $m)
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]
    Check 'A5 segundo clic en «Archivo» cierra (alterna)' (Wait-Log 'menu archivo: cerrado' 4 $m)
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]; [void](Wait-Log 'abierto' 3 $m)
    $m = Mark; Click $h 700 500
    Check 'A6 clic fuera (terminal) cierra' (Wait-Log 'menu archivo: cerrado' 4 $m)
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]; [void](Wait-Log 'abierto' 3 $m)
    $m = Mark; Click $h 600 16
    Check 'A7 clic en la zona de arrastre de la barra cierra' (Wait-Log 'menu archivo: cerrado' 4 $m)
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]; [void](Wait-Log 'abierto' 3 $m)
    $m = Mark; Click $h 800 50
    Check 'A8 clic en la barra de pestañas cierra' (Wait-Log 'menu archivo: cerrado' 4 $m)
    # el terminal conserva el foco tras Esc/cierre: lo escrito llega al shell
    Click $h 700 500
    Key 'ctrl+shift+o'; Key 'esc' 700
    Typ 'echo hola44'; Key 'enter' 900
    $s = (Sessions) -split "`n" | Select-Object -First 1
    $cap = Pane $s
    Check 'A9 tras Esc el terminal sigue recibiendo texto' ($cap -match 'hola44') $cap
    Check 'A10 el texto escrito con el menú abierto no llegó al terminal' ($cap -notmatch 'zzqq') $cap
  }
  # ---------------- B: Alt+F
  if (-not $Only -or $Only -match 'B') {
    Write-Host '== B: Alt+F =='
    $s = (Sessions) -split "`n" | Select-Object -First 1
    Click $h 700 500; Key 'ctrl+u' 200
    Typ 'hola mundo'; Key 'ctrl+a' 300; $m = Mark; Key 'alt+f' 600; Typ 'x'
    $cap = Pane $s
    Check 'B1 con foco en el terminal Alt+F NO abre el menú' (-not (Wait-Log 'menu archivo: abierto' 2 $m))
    Check 'B2 con foco en el terminal Alt+F llega a readline (forward-word)' ($cap -match 'holax mundo') $cap
    Key 'ctrl+u' 200
    # foco fuera del terminal: clic en una fila del árbol de archivos (columna izquierda)
    Click $h 60 106
    $m = Mark; Key 'alt+f'
    Check 'B3 con foco fuera del terminal Alt+F abre el menú' (Wait-Log 'menu archivo: abierto' 4 $m)
    Shot $p 'B3-altf-fuera'
    $m = Mark; Key 'alt+f'
    Check 'B4 Alt+F otra vez cierra' (Wait-Log 'menu archivo: cerrado' 4 $m)
    Click $h 700 500
  }
  # ---------------- C: filas
  if (-not $Only -or $Only -match 'C') {
    Write-Host '== C: filas del menú =='
    $m = Mark; Key 'ctrl+shift+o'; [void](Wait-Log 'inexistentes=' 6 $m)
    Check 'C1 la carpeta inexistente se detecta (inexistentes=1)' ((Since $m) -match 'inexistentes=1') (Since $m)
    Shot $p 'C1-menu-con-atenuada'
    Key 'down'; Key 'down'   # Claude, FavA
    $m = Mark; Key 'enter' 1500
    Check 'C2 Enter sobre una favorita abre su pestaña' ((Tabs-Count) -eq 2) "pestañas=$(Tabs-Count)"
    Check 'C2b la pestaña activa es la de la favorita' ((Active-Origin).ToLower() -eq "$Root\FavA".ToLower()) (Active-Origin)
    Shot $p 'C2-favorita-abierta'
    # abrirla otra vez desde el menú: enfoca sin duplicar
    Click $h 90 16; Key 'down'; Key 'down'; Key 'enter' 1500
    Check 'C3 abrirla otra vez enfoca (sigue habiendo 2 pestañas)' ((Tabs-Count) -eq 2) "pestañas=$(Tabs-Count)"
    # filas: 0 Abrir, 1 Claude, 2 [Fav], 3 FavA★, 4 [Rec], 5 FavA, 6 Proy, 7 RecB, 8 NoExiste, 9 Borrar
    $m = Mark; Click $h 90 16; [void](Wait-Log 'inexistentes=' 6 $m)
    Click $h $STAR_R (RowY 7)
    Start-Sleep -Milliseconds 600
    Check 'C4 clic en ☆ de «RecB» la fija (persistido)' (@((Book).favorites | Where-Object { $_.path.ToLower() -eq "$Root\RecB".ToLower() }).Count -eq 1) (J (Book).favorites)
    Check 'C5 el menú sigue abierto tras ★' (-not ((Since $m) -match 'menu archivo: cerrado'))
    Shot $p 'C4-recb-fijada'
    # ahora hay 2 favoritas: filas 0 Abrir, 1 Claude, 2 [Fav], 3 FavA★, 4 RecB★, 5 [Rec], 6 FavA, 7 Proy, 8 RecB★, 9 NoExiste, 10 Borrar
    Click $h $X_R (RowY 9)
    Start-Sleep -Milliseconds 600
    Check 'C6 clic en × de «NoExiste» la quita de recientes' (@((Book).recents | Where-Object { $_.path -like '*NoExiste*' }).Count -eq 0) (J (Book).recents)
    Check 'C7 el menú sigue abierto tras ×' (-not ((Since $m) -match 'menu archivo: cerrado'))
    Click $h $STAR_FAV (RowY 4)
    Start-Sleep -Milliseconds 600
    Check 'C8 clic en ★ de la favorita «RecB» la quita' (@((Book).favorites | Where-Object { $_.path.ToLower() -eq "$Root\RecB".ToLower() }).Count -eq 0) (J (Book).favorites)
    Shot $p 'C5-tras-quitar'
    # teclado: Espacio fija, Supr quita la reciente seleccionada
    Key 'home'; for ($i = 0; $i -lt 5; $i++) { Key 'down' 150 }   # Abrir -> Claude -> FavA★ -> FavA -> Proy -> RecB
    Key 'space' 500
    Check 'C9 Espacio sobre una reciente la fija' (@((Book).favorites | Where-Object { $_.path.ToLower() -eq "$Root\RecB".ToLower() }).Count -eq 1) (J (Book).favorites)
    Key 'space' 500
    Check 'C10 Espacio otra vez la quita' (@((Book).favorites | Where-Object { $_.path.ToLower() -eq "$Root\RecB".ToLower() }).Count -eq 0) (J (Book).favorites)
    Key 'delete' 500
    Check 'C11 Supr quita la reciente seleccionada' (@((Book).recents | Where-Object { $_.path.ToLower() -eq "$Root\RecB".ToLower() }).Count -eq 0) (J (Book).recents)
    # clic en una reciente abierta («Proy») la enfoca sin duplicar y cierra el menú
    $m = Mark; Click $h 150 (RowY 6)
    Check 'C12 clic en una reciente cierra el menú' (Wait-Log 'menu archivo: cerrado' 4 $m)
    Check 'C13 «Proy» ya estaba abierta: sin pestaña nueva' ((Tabs-Count) -eq 2) "pestañas=$(Tabs-Count)"
    Check 'C14 la pestaña activa es «Proy»' ((Active-Origin).ToLower() -eq "$Root\Proy".ToLower()) (Active-Origin)
    # «Borrar recientes»
    Click $h 90 16; Start-Sleep -Milliseconds 500; Key 'end'; Key 'enter' 600
    Check 'C15 «Borrar recientes» vacía la lista' (@((Book).recents).Count -eq 0) (J (Book).recents)
    Check 'C16 las favoritas se conservan' (@((Book).favorites).Count -eq 1) (J (Book).favorites)
    Shot $p 'C6-recientes-borradas'
    Key 'esc'
  }
  # ---------------- D: «Abrir carpeta…» (selector nativo)
  if (-not $Only -or $Only -match 'D') {
    Write-Host '== D: Abrir carpeta… =='
    $nT = Tabs-Count
    $m = Mark; Click $h $ARCHIVO[0] $ARCHIVO[1]; Start-Sleep -Milliseconds 600
    $t0 = Get-Date; Click $h 150 (RowY 0)
    $dlg = @(); for ($i = 0; $i -lt 40 -and -not $dlg; $i++) { $dlg = [In44]::Dialogs($p.Id); Start-Sleep -Milliseconds 150 }
    Check 'D1 «Abrir carpeta…» abre el selector nativo' ($dlg.Count -ge 1) ($dlg -join ';')
    Check 'D2 el menú se cerró al abrir el selector' ((Since $m) -match 'menu archivo: cerrado')
    Write-Host "     selector: $($dlg -join ' ; ')"
    Key 'esc' 1200
    Check 'D3 cancelar no hace nada (sin pestaña nueva)' ((Tabs-Count) -eq $nT) "pestañas=$(Tabs-Count) antes=$nT"
    Check 'D4b el selector se cerró (log)' (Wait-Log 'selector de carpeta: cerrado' 4 $m)
    $s = (Sessions) -split "`n" | Select-Object -First 1
    Typ 'echo foco44'; Key 'enter' 900
    $cap = Pane (((Sessions) -split "`n") | Where-Object { $_ -like '*proy*' } | Select-Object -First 1)
    Check 'D5 tras cancelar, el foco vuelve al terminal (el texto llega)' ($cap -match 'foco44') $cap
    # elegir una carpeta: escribir su ruta en el cuadro y Enter
    $m = Mark; Key 'ctrl+shift+o'; Key 'enter' 300
    $dlg = @(); for ($i = 0; $i -lt 40 -and -not $dlg; $i++) { $dlg = [In44]::Dialogs($p.Id); Start-Sleep -Milliseconds 150 }
    Typ "$Root\Pick"; Key 'enter' 900; if ([In44]::Dialogs($p.Id).Count) { Key 'enter' 1500 }
    Check 'D6 elegir una carpeta abre su pestaña' ((Tabs-Count) -eq $nT + 1) "pestañas=$(Tabs-Count) antes=$nT"
    Check 'D7 la carpeta elegida entra en recientes' (@((Book).recents | Where-Object { $_.path.ToLower() -eq "$Root\Pick".ToLower() }).Count -eq 1) (J (Book).recents)
    Shot $p 'D7-carpeta-elegida'
    # elegir la ya abierta: enfoca, no duplica
    Key 'ctrl+shift+o'; Key 'enter' 300
    $dlg = @(); for ($i = 0; $i -lt 40 -and -not $dlg; $i++) { $dlg = [In44]::Dialogs($p.Id); Start-Sleep -Milliseconds 150 }
    Typ "$Root\Proy"; Key 'enter' 900; if ([In44]::Dialogs($p.Id).Count) { Key 'enter' 1500 }
    Check 'D8 elegir una carpeta ya abierta la enfoca (sin pestaña nueva)' ((Tabs-Count) -eq $nT + 1) "pestañas=$(Tabs-Count) esperadas=$($nT + 1)"
    Check 'D9 la pestaña activa es «Proy»' ((Active-Origin).ToLower() -eq "$Root\Proy".ToLower()) (Active-Origin)
  }
  # ---------------- E: barra de título (sin regresión de la story 38)
  if (-not $Only -or $Only -match 'E') {
    Write-Host '== E: barra de título =='
    $r0 = Rect $h; $w0 = $r0.r - $r0.l; $h0 = $r0.b - $r0.t
    Click $h 700 16 2; Start-Sleep -Milliseconds 800
    Check 'E1 doble clic en la zona de arrastre maximiza' ([In44]::IsZoomed($h))
    Shot $p 'E1-maximizada'
    $r1 = Rect $h
    Click $h 700 16 2; Start-Sleep -Milliseconds 800
    $r2 = Rect $h
    Check 'E2 doble clic otra vez restaura (mismo tamaño)' ((-not [In44]::IsZoomed($h)) -and (($r2.r - $r2.l) -eq $w0) -and (($r2.b - $r2.t) -eq $h0)) "$($r2.r - $r2.l)x$($r2.b - $r2.t) vs ${w0}x$h0"
    # arrastre desde la zona de arrastre
    $r2 = Rect $h
    [void][In44]::SetCursorPos($r2.l + 700, $r2.t + 16); Start-Sleep -Milliseconds 300
    [In44]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
    foreach ($k in 1..10) { [void][In44]::SetCursorPos($r2.l + 700 + $k * 12, $r2.t + 16 + $k * 6); Start-Sleep -Milliseconds 40 }
    [In44]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500
    $r3 = Rect $h
    Check 'E3 arrastrar la barra mueve la ventana' (($r3.l - $r2.l) -gt 80 -and ($r3.t - $r2.t) -gt 30) "dx=$($r3.l - $r2.l) dy=$($r3.t - $r2.t)"
    # arrastrar desde «Archivo» NO mueve la ventana (es botón, no zona de arrastre)
    [void][In44]::SetCursorPos($r3.l + 90, $r3.t + 16); Start-Sleep -Milliseconds 300
    [In44]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
    foreach ($k in 1..10) { [void][In44]::SetCursorPos($r3.l + 90 + $k * 12, $r3.t + 16 + $k * 6); Start-Sleep -Milliseconds 40 }
    [In44]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500
    $r4 = Rect $h
    Check 'E4 arrastrar desde «Archivo» no mueve la ventana' (($r4.l -eq $r3.l) -and ($r4.t -eq $r3.t)) "dx=$($r4.l - $r3.l) dy=$($r4.t - $r3.t)"
    Key 'esc' 400
    [void][In44]::SetWindowPos($h, [IntPtr]::Zero, 100, 60, 1216, 808, 4); Start-Sleep -Milliseconds 500
    # botones de ventana
    Click $h 1139 16; Start-Sleep -Milliseconds 800
    Check 'E5 botón maximizar' ([In44]::IsZoomed($h))
    $rw = { $r = Rect $h; $r.r - $r.l }
    Click $h ((& $rw) - 77) 16; Start-Sleep -Milliseconds 800
    Check 'E6 botón restaurar' (-not [In44]::IsZoomed($h))
    Click $h ((& $rw) - 124) 16; Start-Sleep -Milliseconds 1000
    Check 'E7 botón minimizar' ([In44]::IsIconic($h))
    [void][In44]::ShowWindow($h, 9); Start-Sleep -Milliseconds 800; Set-AppForeground $h
    Check 'E8 la ventana se restaura tras minimizar' (-not [In44]::IsIconic($h))
    Shot $p 'E8-tras-botones'
  }
  # ---------------- F: paleta con prefijo >
  if (-not $Only -or $Only -match 'F') {
    Write-Host '== F: paleta > =='
    Set-AppForeground $h; Click $h 700 500
    $m = Mark; Key 'ctrl+shift+p' 700
    Typ '>'
    Shot $p 'F1-paleta-comandos'
    Typ 'fijar'; Key 'enter' 900
    Check 'F1 «Fijar carpeta como favorita» desde la paleta' (@((Book).favorites | Where-Object { $_.path.ToLower() -eq (Active-Origin).ToLower() }).Count -eq 1) "activo=$(Active-Origin) fav=$(J (Book).favorites)"
    $n0 = @((Sessions) -split "`n" | Where-Object { $_ }).Count
    Key 'ctrl+shift+p' 700; Typ '>nuevo'; Key 'enter' 2500
    $n1 = @((Sessions) -split "`n" | Where-Object { $_ }).Count
    Check 'F2 «Nuevo terminal» desde la paleta crea una sesión' ($n1 -eq $n0 + 1) "antes=$n0 despues=$n1"
    Key 'ctrl+shift+p' 700; Typ '>quitar'; Key 'enter' 900
    Check 'F3 «Quitar carpeta como favorita» desde la paleta' (@((Book).favorites | Where-Object { $_.path.ToLower() -eq (Active-Origin).ToLower() }).Count -eq 0) (J (Book).favorites)
  }
  # ---------------- G: claude aquí desde el menú y persistencia
  if (-not $Only -or $Only -match 'G') {
    Write-Host '== G: Abrir Claude aquí, persistencia =='
    Click $h 700 500
    $n0 = @((Sessions) -split "`n" | Where-Object { $_ }).Count
    Click $h $ARCHIVO[0] $ARCHIVO[1]; Start-Sleep -Milliseconds 500; Click $h 150 (RowY 1); Start-Sleep -Milliseconds 3000
    $n1 = @((Sessions) -split "`n" | Where-Object { $_ }).Count
    Check 'G1 «Abrir Claude aquí» del menú crea un panel' ($n1 -eq $n0 + 1) "antes=$n0 despues=$n1"
    Shot $p 'G1-claude-aqui'
    # fijar una carpeta, cerrar con el botón de la ventana y comprobar persistencia tras reiniciar
    Click $h $ARCHIVO[0] $ARCHIVO[1]; Start-Sleep -Milliseconds 500
    $m = Mark; Click $h 150 (RowY 3); Start-Sleep -Milliseconds 300
    Stop-App $a
    $bk = Book
    Check 'G2 folders.json válido tras cerrar' ($null -ne $bk -and @($bk.recents).Count -ge 1) (J $bk)
    $a = Start-App @() $null -NoOpen
    $h = $a.h; $p = $a.p
    Click $h $ARCHIVO[0] $ARCHIVO[1]; Start-Sleep -Milliseconds 1500
    Shot $p 'G3-tras-reinicio'
    $b2 = Book
    Check 'G3 las listas persisten tras reiniciar' ((J $b2.favorites) -eq (J $bk.favorites)) "antes=$(J $bk.favorites) despues=$(J $b2.favorites)"
    Key 'esc' 400
  }
  Stop-App $a
} finally {
  Stop-App $a
  Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
}
if ($fails) { "FALLOS: $fails"; exit 1 } else { 'TODO OK' }
