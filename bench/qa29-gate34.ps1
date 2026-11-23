<#
 gate34.ps1 - e2e de la story 34 (edición ligera en el visor) con la app REAL (build con --features test-hooks).
 Modelo: gate23.ps1 / gate20.ps1. Estado propio: AGM_STATE_DIR y LOCALAPPDATA = <Root>\state|local, socket tmux qa29gs, carpetas
 /tmp/qa29gw (WSL) y <Root>\win (Windows). Solo mata por PID exacto lo que lanza. No toca ~/.claude/settings.json, el socket -L agm,
 las sesiones del usuario ni el helper instalado: la app lanza el helper COMPILADO del worktree (AGM_HELPER_BIN, aislado: XDG_RUNTIME_DIR
 temporal) copiado a /tmp/qa29g/agm-helper.
 Los pasos usan AGM_TEST_SCRIPT (ver CodeView::test_step): treeopen, edit, etype (texto por el camino de WM_CHAR/IME), ekey, ecursor, esave,
 edlg:<n> (botón del diálogo), eclose/eexit/closereq, estate, elat. Con el escritorio BLOQUEADO no se usa teclado ni ratón: el texto de prueba se
 entrega con PostMessage(WM_CHAR) a la ventana (el mismo camino que una tecla muerta ya compuesta, AltGr o IME) y se comprueba que no llega a tmux.
 Escenarios: crlf | noedit | conflict | dirty | exit | focus | focusreal | eol | ime | keys | perf | all (+ shot con -Out <carpeta>: capturas PNG)     (-Where wsl|win para crlf/noedit/conflict)
   .\gate34.ps1 -Exe C:\Users\angel\dev\qa29g-run\agcia.exe -Scenario all
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Scenario = 'all', [string]$Root = 'C:\Users\angel\dev\qa29-run\g34', [int]$StepMs = 1200, [string]$Out = '')
$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
. "$PSScriptRoot\focus.ps1"
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class G34 {
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool r);
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  public static void Sc(ushort sc, bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = sc; i[0].ki.fl = 8u | (up ? 2u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
  [DllImport("user32.dll", EntryPoint="PostMessageW")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PostThreadMessage(uint t, uint m, IntPtr w, IntPtr l);
}
'@
$fails = 0
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }
function Ok($m) { Write-Host "ok:   $m" }
function Check($n, $c, $d = '') { if ($c) { Ok $n } else { Fail "$n $d" } }
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
$Sock = 'qa29gs'
$LogPath = "$Root\local\agm\logs\agm.log"
$WslDir = '/tmp/qa29gw'
$WinDir = "$Root\win"
function Sha([byte[]]$b) { ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($b))).Replace('-', '').ToLower() }
function Bytes($where, $name) { if ($where -eq 'wsl') { [IO.File]::ReadAllBytes("\\wsl.localhost\Ubuntu\tmp\qa29gw\$name") } else { [IO.File]::ReadAllBytes("$WinDir\$name") } }
function Put($where, $name, [byte[]]$b) {
  if ($where -eq 'wsl') { [IO.File]::WriteAllBytes("\\wsl.localhost\Ubuntu\tmp\qa29gw\$name", $b) } else { [IO.File]::WriteAllBytes("$WinDir\$name", $b) }
}
function Cwd($where) { if ($where -eq 'wsl') { $WslDir } else { $WinDir } }
function LogText {
  if (-not (Test-Path $LogPath)) { return '' }
  try { $fs = New-Object IO.FileStream($LogPath, 'Open', 'Read', 'ReadWrite,Delete'); $sr = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8); $t = $sr.ReadToEnd(); $sr.Close(); $t } catch { '' }
}
function Leftovers($where) {
  $d = if ($where -eq 'wsl') { '\\wsl.localhost\Ubuntu\tmp\qa29gw' } else { $WinDir }
  @(Get-ChildItem -Force $d -ErrorAction SilentlyContinue | Where-Object { $_.Name -like '*.agm-*.tmp' })
}
function Wait-Log($rx, [int]$sec, [int]$from = 0) {
  $t0 = Get-Date
  while (((Get-Date) - $t0).TotalSeconds -lt $sec) { $l = LogText; if ($l.Length -gt $from -and $l.Substring($from) -match $rx) { return $true }; Start-Sleep -Milliseconds 200 }
  return $false
}
function Prep {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory "$Root\state", "$Root\local", $WinDir -Force | Out-Null
  Wsl "rm -rf $WslDir; mkdir -p $WslDir; tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
}
function Start-App($where, $steps, $extraEnv = @{}) {
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_SCRIPT = $steps; $env:AGM_TEST_STEP_MS = "$StepMs"
  $env:AGM_HELPER_BIN = '/tmp/qa29g/agm-helper'
  foreach ($k in $extraEnv.Keys) { Set-Item "env:$k" $extraEnv[$k] }
  Remove-Item $LogPath -ErrorAction SilentlyContinue
  $a = @('--cmd', 'bash', '--cwd', (Cwd $where), '--socket', $Sock, '--session', "$Sock-0")
  Start-Process -FilePath $Exe -ArgumentList $a -PassThru
}
function Stop-App($p) {
  if ($p) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  Start-Sleep -Milliseconds 700
  Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
}
function Run-App($where, $steps, $okRx, [int]$sec = 40) {
  $p = Start-App $where $steps
  $done = Wait-Log $okRx $sec
  Start-Sleep -Milliseconds 800
  Stop-App $p
  return $done
}
# bytes de prueba: líneas Windows-1252 con CRLF (acentos como 0xE9/0xF1: NO UTF-8)
function Win1252Crlf([int]$n = 30) {
  $e = [Text.Encoding]::GetEncoding(1252); $sb = New-Object Text.StringBuilder
  for ($i = 1; $i -le $n; $i++) { [void]$sb.Append("l$([char]0xED)nea {0:D2}: canci$([char]0xF3)n a$([char]0xF1)o`r`n" -f $i) }
  return $e.GetBytes($sb.ToString())
}
function Subseq([byte[]]$b, $from, $len) { $r = New-Object byte[] $len; [Array]::Copy($b, $from, $r, 0, $len); $r }
function LineOffset([byte[]]$b, $line) { $off = 0; $l = 1; for ($i = 0; $i -lt $b.Length -and $l -lt $line; $i++) { if ($b[$i] -eq 10) { $l++; $off = $i + 1 } }; $off }
function EqBytes([byte[]]$a, [byte[]]$b) { if ($a.Length -ne $b.Length) { return $false }; for ($i = 0; $i -lt $a.Length; $i++) { if ($a[$i] -ne $b[$i]) { return $false } }; return $true }
function Diff-Count([byte[]]$a, [byte[]]$b) { $n = 0; $m = [Math]::Min($a.Length, $b.Length); for ($i = 0; $i -lt $m; $i++) { if ($a[$i] -ne $b[$i]) { $n++ } }; $n + [Math]::Abs($a.Length - $b.Length) }

# ------------------------------------------------------------------------------------------------ crlf
function Test-Crlf($where) {
  Write-Host "== crlf ($where): archivo Windows-1252 + CRLF; edito una línea y guardo =="
  Prep
  $orig = Win1252Crlf 30; Put $where 'qa29gcrlf.txt' $orig
  $steps = 'treeopen:qa29gcrlf.txt,edit,edlg:1,estate,ecursor:10:8,etype:ZZ,estate,esave,estate'
  Run-App $where $steps 'editor: guardado .*limpio=true' 45 | Out-Null
  $lg = LogText
  $lg -split "`n" | Where-Object { $_ -match 'editor' } | ForEach-Object { Write-Host "  $_" }
  $now = Bytes $where 'qa29gcrlf.txt'
  $off = (LineOffset $orig 10) + 7
  $exp = New-Object System.Collections.Generic.List[byte]; $exp.AddRange([byte[]](Subseq $orig 0 $off)); $exp.AddRange([byte[]](0x5A, 0x5A)); $exp.AddRange([byte[]](Subseq $orig $off ($orig.Length - $off)))
  Write-Host ("  sha original {0}`n  sha guardado {1}; bytes {2} -> {3}; diferentes={4}" -f (Sha $orig), (Sha $now), $orig.Length, $now.Length, (Diff-Count $orig $now))
  Check "${where}: aparece el diálogo de Windows-1252 y se edita" ($lg -match 'diálogo Windows1252' -and $lg -match 'edicion=si')
  Check "${where}: el guardado llegó a disco con WriteOk y quedó limpio" ($lg -match 'editor: guardado .*WriteOk \d+ B sha256=[0-9a-f]{64}.*limpio=true')
  Check "${where}: solo cambian los 2 bytes insertados (+2 B), el resto idéntico" (($now.Length -eq $orig.Length + 2) -and (EqBytes $now $exp.ToArray()))
  $crlf = 0; for ($i = 1; $i -lt $now.Length; $i++) { if ($now[$i] -eq 10 -and $now[$i - 1] -eq 13) { $crlf++ } }
  $lf = 0; for ($i = 0; $i -lt $now.Length; $i++) { if ($now[$i] -eq 10) { $lf++ } }
  Check "${where}: conserva CRLF (30/30) y Windows-1252 (0xED/0xF3/0xF1 intactos, sin BOM ni UTF-8)" (($crlf -eq 30) -and ($lf -eq 30) -and ($now -contains 0xED) -and ($now -contains 0xF3) -and ($now -contains 0xF1) -and -not ($now -contains 0xC3))
  Check "${where}: sin temporales huérfanos .agm-*.tmp" ((Leftovers $where).Count -eq 0)
}

function Test-Noedit($where) {
  Write-Host "== noedit ($where): abrir en edición y guardar sin cambios devuelve el mismo hash =="
  Prep
  $orig = Win1252Crlf 12; Put $where 'qa29gne.txt' $orig
  Run-App $where 'treeopen:qa29gne.txt,edit,edlg:1,estate,esave,estate' 'editor: guardado .*limpio=true' 40 | Out-Null
  $now = Bytes $where 'qa29gne.txt'
  Check "${where}: hash idéntico tras abrir y guardar sin editar" ((Sha $now) -eq (Sha $orig)) ("{0} vs {1}" -f (Sha $now), (Sha $orig))
}

# ------------------------------------------------------------------------------------------------ conflicto
function Test-Conflict($where, $choice) {
  $name = @{ 0 = 'cancelar'; 1 = 'recargar'; 2 = 'sobrescribir' }[$choice]
  Write-Host "== conflict ($where): cambio externo; guardo y elijo «$name» =="
  Prep
  $orig = [Text.Encoding]::ASCII.GetBytes((1..10 | ForEach-Object { "linea $_" }) -join "`n"); $orig = $orig + [byte]10
  Put $where 'qa29gc.txt' $orig
  $steps = "treeopen:qa29gc.txt,edit,ecursor:1:1,etype:AAA,estate,estate,estate,esave,estate,edlg:$choice,estate,estate"
  $p = Start-App $where $steps
  if (-not (Wait-Log 'editor-estado: edicion=si sucio=True' 40)) { Fail "${where}/${name}: no llegó a editar"; Stop-App $p; return }
  $ext = [Text.Encoding]::ASCII.GetBytes("EXTERNO`n"); Put $where 'qa29gc.txt' ($ext + $orig)   # otro proceso cambia el fichero
  $got = Wait-Log 'diálogo Conflict' 20
  Check "${where}/${name}: el conflicto externo abre el diálogo (sobrescribir/recargar)" $got
  Wait-Log 'diálogo Conflict -> botón' 15 | Out-Null
  Start-Sleep -Milliseconds 2500
  $lg = LogText; $now = Bytes $where 'qa29gc.txt'
  $lg -split "`n" | Where-Object { $_ -match 'editor' } | ForEach-Object { Write-Host "  $_" }
  Stop-App $p
  $mine = [Text.Encoding]::ASCII.GetBytes("AAA") + $orig
  switch ($choice) {
    0 { Check "${where}/cancelar: no se escribió nada (queda la versión externa) y el documento sigue sucio" ((EqBytes $now ($ext + $orig)) -and ($lg -match 'editor-estado: edicion=si sucio=True' ) -and ($lg -notmatch 'limpio=true')) }
    1 { Check "${where}/recargar: el disco no cambia y el documento queda limpio con el texto externo" ((EqBytes $now ($ext + $orig)) -and ($lg -match 'recargado desde disco') -and ($lg -match 'estado: edicion=si sucio=False')) }
    2 { Check "${where}/sobrescribir: queda MI versión en disco, limpia solo tras WriteOk" ((EqBytes $now $mine) -and ($lg -match 'sobrescribiendo') -and ($lg -match 'WriteOk .*limpio=true')) }
  }
}

# ------------------------------------------------------------------------------------------------ salir de edición
function Test-Exit {
  Write-Host "== exit: «Solo lectura» con cambios pregunta; Guardar vuelve al visor con el texto nuevo =="
  Prep
  Put 'wsl' 'qa29gx.txt' ([Text.Encoding]::UTF8.GetBytes("uno`ndos`n"))
  Run-App 'wsl' 'treeopen:qa29gx.txt,edit,ecursor:1:1,etype:Z,eexit,edlg:2,estate,estate' 'editor-estado: edicion=no' 40 | Out-Null
  $lg = LogText
  $lg -split "`n" | Where-Object { $_ -match 'editor|visor:' } | ForEach-Object { Write-Host "  $_" }
  Check 'eexit con cambios abre «¿Guardar?» (ExitEdit)' ($lg -match 'se pide confirmación \(ExitEdit\)')
  Check 'Guardar escribe, sale de edición y el visor se relee (2.ª apertura)' (([regex]::Matches($lg, 'listo para pintar')).Count -ge 2 -and $lg -match 'editor-estado: edicion=no')
  Check 'el archivo tiene el cambio' (EqBytes (Bytes 'wsl' 'qa29gx.txt') ([Text.Encoding]::UTF8.GetBytes("Zuno`ndos`n")))
}

# ------------------------------------------------------------------------------------------------ cerrar con cambios
function Test-Dirty {
  Write-Host "== dirty: cerrar/salir/cambiar de archivo con cambios pide confirmación =="
  foreach ($where in @('wsl', 'win')) {
    Prep
    $orig = [Text.Encoding]::UTF8.GetBytes("uno`ndos`ntres`n"); Put $where 'qa29gd.txt' $orig; Put $where 'qa29ge.txt' $orig
    # × (eclose) cancelado; Ctrl+Shift+W (closereq) cancelado; abrir otro archivo cancelado; descartar
    $steps = 'treeopen:qa29gd.txt,edit,etype:Q,eclose,edlg:0,estate,closereq:0,edlg:0,estate,treeopen:qa29ge.txt,edlg:0,estate,eclose,edlg:1'
    Run-App $where $steps 'diálogo Discard\(Close\) -> botón 1' 50 | Out-Null
    $lg = LogText
    $lg -split "`n" | Where-Object { $_ -match 'editor' } | ForEach-Object { Write-Host "  $_" }
    Check "${where}: × con cambios abre «¿Guardar?»" ($lg -match 'cambios sin guardar en .*qa29gd.txt: se pide confirmación \(Close\)')
    Check "${where}: cerrar la pestaña con cambios abre «¿Guardar?»" ($lg -match 'se pide confirmación \(CloseTab\(')
    Check "${where}: abrir otro archivo con cambios abre «¿Guardar?»" ($lg -match 'se pide confirmación \(Open\(')
    Check "${where}: Cancelar deja el editor abierto y sucio" ((([regex]::Matches($lg, '(?i)editor-estado: edicion=si sucio=true')).Count) -ge 3)
    Check "${where}: Descartar cierra sin escribir (hash intacto)" (((Sha (Bytes $where 'qa29gd.txt')) -eq (Sha $orig)) -and ($lg -match 'cambios descartados'))
    # Guardar y cerrar
    Prep; Put $where 'qa29gd.txt' $orig
    Run-App $where 'treeopen:qa29gd.txt,edit,ecursor:1:1,etype:Q,eclose,edlg:2' 'editor: guardado .*limpio=true' 40 | Out-Null
    $now = Bytes $where 'qa29gd.txt'
    Check "${where}: Guardar escribe y cierra (solo +1 B)" ((EqBytes $now ([Text.Encoding]::UTF8.GetBytes("Quno`ndos`ntres`n"))))
  }
  # cerrar la ventana con cambios
  Write-Host "-- cerrar la VENTANA con cambios --"
  Prep; Put 'wsl' 'qa29gd.txt' ([Text.Encoding]::UTF8.GetBytes("uno`n"))
  $p = Start-App 'wsl' 'treeopen:qa29gd.txt,edit,etype:Q,estate'
  Wait-Log 'editor-estado: edicion=si sucio=True' 30 | Out-Null
  $h = [FG]::ByPid([uint32]$p.Id)
  Check 'hay ventana principal' ($h.Count -gt 0)
  if ($h.Count -gt 0) { [void][G34]::PostMessage($h[0], 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }   # WM_CLOSE
  $ok = Wait-Log 'diálogo Discard\(CloseWindow\)' 10
  $alive = -not $p.HasExited
  Check 'cerrar la ventana con cambios abre el diálogo y NO cierra la app' ($ok -and $alive)
  Stop-App $p
}

# ------------------------------------------------------------------------------------------------ EOL mezclados y Windows-1252
function Test-Eol {
  Write-Host "== eol: finales mezclados (normaliza tras confirmar) y carácter no representable =="
  foreach ($where in @('wsl', 'win')) {
    Prep
    $mixed = [Text.Encoding]::ASCII.GetBytes("a`r`nb`nc`r`nd`r`n"); Put $where 'qa29gm.txt' $mixed
    Run-App $where 'treeopen:qa29gm.txt,edit,ecursor:1:2,etype:X,esave,edlg:1' 'editor: guardado .*limpio=true' 40 | Out-Null
    $lg = LogText; $now = Bytes $where 'qa29gm.txt'
    Check "${where}: guardar con finales mezclados pide confirmar la normalización" ($lg -match 'diálogo MixedEol')
    Check "${where}: tras confirmar, todo CRLF (dominante) y solo cambió lo editado" (EqBytes $now ([Text.Encoding]::ASCII.GetBytes("aX`r`nb`r`nc`r`nd`r`n")))
    Prep
    $w = Win1252Crlf 3; Put $where 'qa29gu.txt' $w
    Run-App $where "treeopen:qa29gu.txt,edit,edlg:1,ecursor:1:1,etype:$([char]0x2192),esave,edlg:1" 'editor: guardado .*limpio=true' 40 | Out-Null
    $lg = LogText; $now = Bytes $where 'qa29gu.txt'
    Check "${where}: carácter fuera de Windows-1252 abre el diálogo de conversión" ($lg -match 'diálogo Unmappable')
    Check "${where}: convertido a UTF-8 (0xC3 0xAD de í; flecha E2 86 92) y guardado" (($now -join ',') -match '226,134,146' -and ($now -join ',') -match '195,173')
  }
}

# ------------------------------------------------------------------------------------------------ texto por el camino de WM_CHAR
function Test-Ime {
  Write-Host "== ime: WM_CHAR real a la ventana (tecla muerta compuesta, AltGr, IME): llega al editor y NO a tmux =="
  Prep
  $orig = [Text.Encoding]::UTF8.GetBytes("fin`n"); Put 'wsl' 'qa29gi.txt' $orig
  $steps = 'treeopen:qa29gi.txt,edit,ecursor:1:1,' + ((1..8 | ForEach-Object { 'estate' }) -join ',') + ',esave,estate'
  $p = Start-App 'wsl' $steps
  if (-not (Wait-Log 'editor-estado: edicion=si' 40)) { Fail 'no llegó a edición'; Stop-App $p; return }
  $h = [FG]::ByPid([uint32]$p.Id); $hw = $h[0]
  Start-Sleep -Milliseconds 600
  # ´a -> á (0xE1), ~n -> ñ (0xF1), AltGr {} (0x7B/0x7D), Ñ y un emoji como par sustituto
  foreach ($c in @(0xE1, 0xF1, 0x7B, 0x7D, 0xD1, 0xD83D, 0xDE00)) { [void][G34]::PostMessage($hw, 0x0102, [IntPtr]$c, [IntPtr]1); Start-Sleep -Milliseconds 80 }
  Wait-Log 'editor: guardado .*limpio=true' 30 | Out-Null
  Start-Sleep -Milliseconds 800
  $now = Bytes 'wsl' 'qa29gi.txt'
  $pane = Wsl "tmux -L $Sock capture-pane -p -t $Sock-0 -S -50 2>/dev/null"
  Stop-App $p
  $exp = [Text.Encoding]::UTF8.GetBytes("$([char]0xE1)$([char]0xF1){}$([char]0xD1)$([char]::ConvertFromUtf32(0x1F600))fin`n")
  Write-Host ("  disco: {0}" -f ([BitConverter]::ToString($now)))
  Check 'el texto compuesto (á ñ { } Ñ 😀) quedó en el archivo, UTF-8 correcto' (EqBytes $now $exp)
  Check 'nada de ese texto llegó al terminal (tmux capture-pane)' (($pane -notmatch [char]0xE1) -and ($pane -notmatch [char]0xF1) -and ($pane -notmatch '\{\}'))
  Check 'sin duplicados (cada carácter una sola vez)' (([regex]::Matches([Text.Encoding]::UTF8.GetString($now), [string][char]0xE1)).Count -eq 1)
}


# ------------------------------------------------------------------------------------------------ teclas especiales (WM_KEYDOWN reales)
function Press($hw, [int]$vk, [int]$sc, [bool]$ext = $false) {
  $e = if ($ext) { 0x01000000 } else { 0 }
  [void][G34]::PostMessage($hw, 0x0100, [IntPtr]$vk, [IntPtr]($e -bor ($sc -shl 16) -bor 1)); Start-Sleep -Milliseconds 60
  [void][G34]::PostMessage($hw, 0x0101, [IntPtr]$vk, [IntPtr]($e -bor ($sc -shl 16) -bor 0xC0000001)); Start-Sleep -Milliseconds 60
}
function Typ($hw, [string]$t) { foreach ($c in $t.ToCharArray()) { [void][G34]::PostMessage($hw, 0x0102, [IntPtr][int]$c, [IntPtr]1); Start-Sleep -Milliseconds 60 } }
function Test-Keys {
  Write-Host "== keys: WM_KEYDOWN/WM_CHAR a la ventana: Enter, Tab, Retroceso, Supr, flechas, Fin (sin duplicados ni fuga) =="
  Prep
  Put 'wsl' 'qa29gk.txt' ([Text.Encoding]::UTF8.GetBytes("fin`n"))
  $steps = 'treeopen:qa29gk.txt,edit,ecursor:1:1,' + ((1..9 | ForEach-Object { 'estate' }) -join ',') + ',esave,estate'
  $p = Start-App 'wsl' $steps
  if (-not (Wait-Log 'editor-estado: edicion=si' 40)) { Fail 'no llegó a edición'; Stop-App $p; return }
  $hw = ([FG]::ByPid([uint32]$p.Id))[0]; Start-Sleep -Milliseconds 600
  Typ $hw 'ab'; Press $hw 0x0D 0x1C; Typ $hw 'c'; Press $hw 0x09 0x0F; Typ $hw 'd'; Press $hw 0x08 0x0E
  Press $hw 0x25 0x4B $true; Typ $hw 'e'; Press $hw 0x2E 0x53 $true; Press $hw 0x23 0x4F $true; Typ $hw 'z'
  Wait-Log 'editor: guardado .*limpio=true' 30 | Out-Null
  Start-Sleep -Milliseconds 600
  $now = Bytes 'wsl' 'qa29gk.txt'
  $pane = Wsl "tmux -L $Sock capture-pane -p -t $Sock-0 -S -50 2>/dev/null"
  Stop-App $p
  Write-Host ("  disco: {0}" -f ([BitConverter]::ToString($now)))
  Check 'Enter/Tab/Retroceso/Supr/flechas/Fin editan el texto una sola vez (esperado «ab\ncefinz\n»)' (EqBytes $now ([Text.Encoding]::UTF8.GetBytes("ab`ncefinz`n")))
  Check 'ninguna tecla llegó al terminal (el panel no contiene lo tecleado)' ($pane -notmatch 'abc' -and $pane -notmatch 'cefinz')
}



# ------------------------------------------------------------------------------------------------ D1 (QA 34): el foco vuelve al editor
function Test-Focus {
  Write-Host "== focus: tras cerrar cada diálogo lo tecleado NO llega al panel de tmux (shell real) =="
  $cases = @(
    @{ n = 'guardar-cambios/cancelar'; file = 'u'; steps = 'treeopen:qa29gf.txt,edit,etype:Q,eclose,edlg:0'; wait = 'diálogo Discard\(Close\) -> botón 0' },
    @{ n = 'windows-1252/volver';     file = 'w'; steps = 'treeopen:qa29gf.txt,edit,edlg:0'; wait = 'diálogo Windows1252 -> botón 0' },
    @{ n = 'eol-mezclados/cancelar';  file = 'm'; steps = 'treeopen:qa29gf.txt,edit,etype:Q,esave,edlg:0'; wait = 'diálogo MixedEol -> botón 0' }
  )
  foreach ($c in $cases) {
    Prep
    $b = switch ($c.file) { 'u' { [Text.Encoding]::UTF8.GetBytes("uno`n") } 'w' { Win1252Crlf 3 } 'm' { [Text.Encoding]::ASCII.GetBytes("a`r`nb`nc`r`nd`r`n") } }
    Put 'wsl' 'qa29gf.txt' $b
    $p = Start-App 'wsl' ($c.steps + ',' + ((1..12 | ForEach-Object { 'estate' }) -join ','))
    if (-not (Wait-Log $c.wait 40)) { Fail "$($c.n): no llegó al diálogo"; Stop-App $p; continue }
    Start-Sleep -Milliseconds 1500
    $hw = ([FG]::ByPid([uint32]$p.Id))[0]
    Typ $hw 'zqxzqx'; Press $hw 0x09 0x0F; Press $hw 0x0D 0x1C; Start-Sleep -Milliseconds 800
    $pane = Wsl "tmux -L $Sock capture-pane -p -t $Sock-0 -S -50 2>/dev/null"
    Stop-App $p
    Check "$($c.n): nada llega al panel de la shell tras cerrar el diálogo" ($pane -notmatch 'zqx' -and $pane -notmatch 'command not found')
  }
  # conflicto: cancelar y sobrescribir
  foreach ($choice in 0, 2) {
    Prep; Put 'wsl' 'qa29gf.txt' ([Text.Encoding]::UTF8.GetBytes("uno`n"))
    $p = Start-App 'wsl' ("treeopen:qa29gf.txt,edit,etype:Q,estate,estate,estate,esave,edlg:$choice," + ((1..12 | ForEach-Object { 'estate' }) -join ','))
    Wait-Log 'editor-estado: edicion=si sucio=true' 40 | Out-Null
    Put 'wsl' 'qa29gf.txt' ([Text.Encoding]::UTF8.GetBytes("ajeno`n"))
    Wait-Log "diálogo Conflict -> botón $choice" 25 | Out-Null; Start-Sleep -Milliseconds 2500
    $hw = ([FG]::ByPid([uint32]$p.Id))[0]
    Typ $hw 'zqxzqx'; Press $hw 0x0D 0x1C; Start-Sleep -Milliseconds 800
    $pane = Wsl "tmux -L $Sock capture-pane -p -t $Sock-0 -S -50 2>/dev/null"
    Stop-App $p
    Check "conflicto/botón ${choice}: nada llega al panel de la shell" ($pane -notmatch 'zqx' -and $pane -notmatch 'command not found')
  }
}


# ------------------------------------------------------------------------------------------------ D5/O5: teclado REAL tras cerrar un diálogo, SIN clic
function Test-FocusReal {
  Write-Host "== focusreal: teclado real (SendInput) tras cerrar el diálogo, sin clic: el texto y Ctrl+S llegan al editor =="
  if (Get-Process LogonUI -ErrorAction SilentlyContinue) { Write-Host 'SALTADO: escritorio bloqueado'; return }
  if ([G34]::IdleSec() -lt 5) { Write-Host 'SALTADO: usuario activo'; return }
  Prep; Put 'wsl' 'qa29gr.txt' ([Text.Encoding]::UTF8.GetBytes("uno`n"))
  $p = Start-App 'wsl' ('treeopen:qa29gr.txt,edit,etype:Q,eclose,edlg:0,' + ((1..14 | ForEach-Object { 'estate' }) -join ','))
  try {
    $hw = Get-AppWindow $p
    Set-AppForeground $hw   # primero la ventana activa (cambiar la activación en pleno diálogo no es el caso real); aborta sin inyectar
    if (-not (Wait-Log 'diálogo Discard\(Close\) -> botón 0' 40)) { throw 'no llegó al diálogo' }
    Start-Sleep -Milliseconds 800
    [G34]::Sc(0x2C, $false); Start-Sleep -Milliseconds 40; [G34]::Sc(0x2C, $true); Start-Sleep -Milliseconds 200   # z
    [G34]::Sc(0x1D, $false); Start-Sleep -Milliseconds 30; [G34]::Sc(0x1F, $false); Start-Sleep -Milliseconds 40; [G34]::Sc(0x1F, $true); [G34]::Sc(0x1D, $true)   # Ctrl+S
    Wait-Log 'editor: guardado .*limpio=true' 10 | Out-Null
    $pane = Wsl "tmux -L $Sock capture-pane -p -t $Sock-0 -S -50 2>/dev/null"
    $now = Bytes 'wsl' 'qa29gr.txt'
    Check 'tras cerrar el diálogo, sin clic: «z» y Ctrl+S llegan al editor (archivo «Qzuno»)' (EqBytes $now ([Text.Encoding]::UTF8.GetBytes("Qzuno`n"))) ([BitConverter]::ToString($now))
    Check 'y nada llega a tmux' ($pane -notmatch 'z')
  } catch { Fail "focusreal: $_" }
  Stop-App $p
  # O5 (paleta, story 25): Ctrl+P con el editor enfocado, Esc, y teclear SIN clic
  Prep; Put 'wsl' 'qa29gr.txt' ([Text.Encoding]::UTF8.GetBytes("uno`n"))
  $p = Start-App 'wsl' ('treeopen:qa29gr.txt,edit,' + ((1..16 | ForEach-Object { 'estate' }) -join ','))
  try {
    $hw = Get-AppWindow $p; Set-AppForeground $hw
    Wait-Log 'editor-foco: visor_enfocado=true' 40 | Out-Null; Start-Sleep -Milliseconds 800
    [G34]::Sc(0x1D, $false); Start-Sleep -Milliseconds 30; [G34]::Sc(0x19, $false); Start-Sleep -Milliseconds 40; [G34]::Sc(0x19, $true); [G34]::Sc(0x1D, $true); Start-Sleep -Milliseconds 800
    if (-not (Wait-Log 'paleta: abierta' 5)) { throw 'Ctrl+P no abrió la paleta' }
    [G34]::Sc(0x01, $false); Start-Sleep -Milliseconds 40; [G34]::Sc(0x01, $true); Start-Sleep -Milliseconds 800
    [G34]::Sc(0x2C, $false); Start-Sleep -Milliseconds 40; [G34]::Sc(0x2C, $true); Start-Sleep -Milliseconds 200
    [G34]::Sc(0x1D, $false); Start-Sleep -Milliseconds 30; [G34]::Sc(0x1F, $false); Start-Sleep -Milliseconds 40; [G34]::Sc(0x1F, $true); [G34]::Sc(0x1D, $true)
    Wait-Log 'editor: guardado .*limpio=true' 10 | Out-Null
    $now = Bytes 'wsl' 'qa29gr.txt'
    Check 'paleta: tras Esc, sin clic, «z» y Ctrl+S llegan al editor (archivo «zuno»)' (EqBytes $now ([Text.Encoding]::UTF8.GetBytes("zuno`n"))) ([BitConverter]::ToString($now))
  } catch { Fail "focusreal/paleta: $_" }
  Stop-App $p
}

# ------------------------------------------------------------------------------------------------ capturas
function Shot-App($p, $name) {
  & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$name.png") 2>&1 | Write-Host
}
function Test-Shot {
  if (-not $Out) { Fail 'indique -Out <carpeta> para las capturas'; return }
  New-Item -ItemType Directory $Out -Force | Out-Null
  Write-Host "== shot: capturas del editor en $Out =="
  $rs = @'
use std::collections::HashMap;

/// Cuenta las palabras de un texto.
fn contar(texto: &str) -> HashMap<String, usize> {
    let mut mapa = HashMap::new();
    for palabra in texto.split_whitespace() {
        *mapa.entry(palabra.to_lowercase()).or_insert(0) += 1; // acumula
    }
    mapa
}

fn main() {
    let r = contar("hola mundo hola");
    println!("{:?} {}", r, r.len());
}
'@
  Prep; Put 'wsl' 'ejemplo.rs' ([Text.Encoding]::UTF8.GetBytes($rs.Replace("`r`n", "`n")))
  $pad = ((1..6 | ForEach-Object { 'estate' }) -join ',')
  # 1) modo edición: visor + modificado + selección
  $p = Start-App 'wsl' ("treeopen:ejemplo.rs,estate,edit,ecursor:5:9,etype:x,ecursor:5:9,ekey:shift+right,ekey:shift+right,ekey:shift+right,ekey:shift+down,$pad")
  Wait-Log 'editor: .* listo para editar' 40 | Out-Null; Start-Sleep -Seconds 12
  Shot-App $p 'edicion-modificado-480px'
  $hw = ([FG]::ByPid([uint32]$p.Id))[0]; [void][G34]::MoveWindow($hw, 20, 20, 1900, 900, $true); Start-Sleep -Seconds 2
  Shot-App $p 'edicion-modificado-ancho'; Stop-App $p
  # 2) solo lectura (antes de editar)
  $p = Start-App 'wsl' ("treeopen:ejemplo.rs,$pad,$pad")
  Start-Sleep -Seconds 6; Shot-App $p 'visor-solo-lectura'; Stop-App $p
  # 3) conflicto
  $p = Start-App 'wsl' ("treeopen:ejemplo.rs,edit,ecursor:1:1,etype:// ,estate,estate,esave,$pad")
  Wait-Log 'editor-estado: edicion=si sucio=true' 40 | Out-Null
  $orig = Bytes 'wsl' 'ejemplo.rs'; Put 'wsl' 'ejemplo.rs' ([Text.Encoding]::UTF8.GetBytes("// externo`n") + $orig)
  Wait-Log 'diálogo Conflict' 20 | Out-Null; Start-Sleep -Milliseconds 900; Shot-App $p 'dialogo-conflicto'; Stop-App $p
  # 4) salir con cambios
  Put 'wsl' 'ejemplo.rs' ([Text.Encoding]::UTF8.GetBytes($rs.Replace("`r`n", "`n")))
  $p = Start-App 'wsl' ("treeopen:ejemplo.rs,edit,ecursor:1:1,etype:// ,eclose,$pad")
  Wait-Log 'diálogo Discard' 40 | Out-Null; Start-Sleep -Milliseconds 900; Shot-App $p 'dialogo-guardar-cambios'; Stop-App $p
  # 5) Windows-1252 y finales mezclados
  Put 'wsl' 'viejo.txt' (Win1252Crlf 12)
  $p = Start-App 'wsl' ("treeopen:viejo.txt,edit,$pad")
  Wait-Log 'diálogo Windows1252' 40 | Out-Null; Start-Sleep -Milliseconds 900; Shot-App $p 'dialogo-windows-1252'; Stop-App $p
  Put 'wsl' 'mezcla.txt' ([Text.Encoding]::ASCII.GetBytes("a`r`nb`nc`r`nd`r`n"))
  $p = Start-App 'wsl' ("treeopen:mezcla.txt,edit,ecursor:1:2,etype:X,esave,$pad")
  Wait-Log 'diálogo MixedEol' 40 | Out-Null; Start-Sleep -Milliseconds 900; Shot-App $p 'dialogo-eol-mezclados'; Stop-App $p
}

# ------------------------------------------------------------------------------------------------ 1 MB
function Test-Perf {
  Write-Host "== perf: archivo de 1 MB: apertura y fotograma al teclear =="
  Prep
  $sb = New-Object Text.StringBuilder; $i = 0
  while ($sb.Length -lt 1048576) { [void]$sb.Append(("fn function_{0}(x: u32) -> u32 {{ let y = x * {0} + 1; /* comentario {0} */ y }} // fin`n" -f $i)); $i++ }
  Put 'wsl' 'big.rs' ([Text.Encoding]::UTF8.GetBytes($sb.ToString()))
  $orig = Bytes 'wsl' 'big.rs'; Write-Host ("  big.rs: {0} B" -f $orig.Length)
  $steps = 'treeopen:big.rs,estate,estate,edit,ecursor:7000:5,' + ((1..14 | ForEach-Object { 'estate' }) -join ',') + ',elat,esave,estate'
  $p = Start-App 'wsl' $steps
  if (-not (Wait-Log 'listo para editar' 40)) { Fail 'no abrió el editor'; Stop-App $p; return }
  Start-Sleep -Milliseconds 2500
  $hw = ([FG]::ByPid([uint32]$p.Id))[0]
  $t0 = Get-Date
  foreach ($i in 1..300) { [void][G34]::PostMessage($hw, 0x0102, [IntPtr](97 + ($i % 26)), [IntPtr]1); Start-Sleep -Milliseconds 30 }
  Write-Host ("  300 caracteres en {0:N1} s" -f ((Get-Date) - $t0).TotalSeconds)
  Wait-Log 'editor-latencia fotograma-editor' 40 | Out-Null
  Wait-Log 'editor: guardado .*limpio=true' 30 | Out-Null
  $lg = LogText
  Stop-App $p
  $lg -split "`n" | Where-Object { $_ -match 'visor: .*(listo para pintar|resaltado completo)|editor: .*listo para editar|editor-latencia|editor: guardado' } | ForEach-Object { Write-Host "  $_" }
  $open = [regex]::Match($lg, 'listo para pintar a los ([\d.]+) ms de abrir'); $ed = [regex]::Match($lg, 'listo para editar en ([\d.]+) ms')
  $fr = [regex]::Match($lg, 'fotograma-editor: n=(\d+) p50=([\d.]+) p99=([\d.]+) max=([\d.]+)')
  Check 'apertura del visor (1 MB) < 100 ms' ($open.Success -and [double]$open.Groups[1].Value -lt 100) ($open.Value)
  Check 'apertura del editor (lectura+decodificación) < 100 ms' ($ed.Success -and [double]$ed.Groups[1].Value -lt 100) ($ed.Value)
  Check 'fotograma del editor al teclear: p99 < 16,7 ms' ($fr.Success -and [double]$fr.Groups[3].Value -lt 16.7 -and [int]$fr.Groups[1].Value -ge 200) ($fr.Value)
  Check 'guardado de 1 MB por el helper con WriteOk' ($lg -match 'editor: guardado .*WriteOk \d+ B .*limpio=true')
}

Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { Write-Host 'NOTA: escritorio BLOQUEADO (LogonUI): sin teclado/ratón reales; solo ganchos y WM_CHAR por PostMessage.' }
$all = $Scenario -eq 'all'
if ($all -or $Scenario -eq 'crlf') { Test-Crlf 'wsl'; Test-Crlf 'win' }
if ($all -or $Scenario -eq 'noedit') { Test-Noedit 'wsl'; Test-Noedit 'win' }
if ($all -or $Scenario -eq 'conflict') { foreach ($w in @('wsl', 'win')) { foreach ($c in 0, 1, 2) { Test-Conflict $w $c } } }
if ($all -or $Scenario -eq 'dirty') { Test-Dirty }
if ($all -or $Scenario -eq 'exit') { Test-Exit }
if ($all -or $Scenario -eq 'focus') { Test-Focus }
if ($all -or $Scenario -eq 'focusreal') { Test-FocusReal }
if ($all -or $Scenario -eq 'eol') { Test-Eol }
if ($all -or $Scenario -eq 'ime') { Test-Ime }
if ($all -or $Scenario -eq 'keys') { Test-Keys }
if ($all -or $Scenario -eq 'perf') { Test-Perf }
if ($Scenario -eq 'shot') { Test-Shot }
"FALLOS: $fails"
exit $fails
