<#
 compat.ps1 - checklist PRD s.4 (story 06) contra AGCIA (agcia.exe) con `bash`, con y sin tmux (socket propio). Conduce la app por
 --remote-file (w/type/dump/sel/copy/paste/clip/scrollup) e inyecta teclado/raton real con SendInput. Cada comprobacion
 imprime PASS/FAIL/INFO; las visuales dejan PNG en -OutDir (revisar a ojo). Cierra todo lo que lanza.
 Uso: .\compat.ps1 [-Tmux] [-Exe ...agcia.exe] [-OutDir C:\...\compat] [-Only nombre1,nombre2]
 Escenarios: color altscreen less lessresize mouse paste focus keys sync kitty osc wide scrollback select resize close
 Fuente ASCII + BOM: los caracteres no ASCII se construyen por punto de codigo ([char]0x65E5) (ver unicode-test.ps1).
#>
param([switch]$Tmux, [string]$Exe = 'C:\Users\angel\dev\agm\target\release\agcia.exe', [string]$OutDir = 'C:\Users\angel\dev\compat',
      [string]$Socket = 'agm06c', [string[]]$Only = @())
. "$PSScriptRoot\focus.ps1"
$ErrorActionPreference = 'Continue'; $Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class M {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct PT { public int x, y; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, int d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte sc, uint fl, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref PT p);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  static void Send(ushort vk, ushort sc, uint fl) { var i = new IN[1]; i[0].type = 1; i[0].ki.vk = vk; i[0].ki.sc = sc; i[0].ki.fl = fl; SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static void Sc(ushort sc, bool ext, bool up) { Send(0, sc, 8u | (up ? 2u : 0u) | (ext ? 1u : 0u)); }
  public static void Vk(ushort vk, bool ext, bool up) { Send(vk, 0, (up ? 2u : 0u) | (ext ? 1u : 0u)); }
  public static void Uni(char c, bool up) { Send(0, (ushort)c, 4u | (up ? 2u : 0u)); }
}
'@
[void][M]::SetProcessDPIAware()
$tag = if ($Tmux) { 'tmux' } else { 'notmux' }
New-Item -ItemType Directory -Force $OutDir | Out-Null
$cf = "$OutDir\cmd-$tag.txt"; Set-Content $cf '' -Encoding ASCII
function Send($l) { for ($k = 0; $k -lt 10; $k++) { try { Add-Content $cf $l -Encoding UTF8 -ErrorAction Stop; return } catch { Start-Sleep -Milliseconds 40 } } }
function W([string]$s) { Send ('w ' + $s) }
$script:fails = 0
function Check($name, $ok, $detail = '') { if ($ok -eq $true) { "PASS [$tag] $name $detail" } else { $script:fails++; "FAIL [$tag] $name $detail" } }
function Dump($n) { $f = "$OutDir\$tag-$n.txt"; Remove-Item $f -ErrorAction Ignore; Send "dump $f"; for ($i = 0; $i -lt 40 -and -not (Test-Path $f); $i++) { Start-Sleep -Milliseconds 50 }; Start-Sleep -Milliseconds 50; Get-Content $f -Raw -Encoding UTF8 }
function Shot($n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out "$OutDir\$tag-$n.png" | Out-Null }
function Want($s) { return ($Only.Count -eq 0 -or $Only -contains $s) }
function Pause($ms) { Start-Sleep -Milliseconds $ms }
function Tap($sc, [switch]$ext, $mods = @()) {
  foreach ($m in $mods) { [M]::Sc($m, $false, $false); Pause 20 }
  [M]::Sc($sc, [bool]$ext, $false); Pause 30; [M]::Sc($sc, [bool]$ext, $true); Pause 20
  [array]::Reverse($mods); foreach ($m in $mods) { [M]::Sc($m, $false, $true); Pause 20 }
  Pause 100
}
$SHIFT = 0x2A; $CTRL = 0x1D
function UC([int[]]$cps) { -join ($cps | ForEach-Object { [char]::ConvertFromUtf32($_) }) }
# cuadricula -> pantalla (px). cols/rows salen del dump (SIZE=CxR).
function CellXY($dumpText, $col, $row) {
  # El terminal ya no ocupa toda la ventana (barra de pestanas, arbol de ficheros, paneles): el origen y la celda salen de
  # GEOM=ox,oy,cw,ch,pad del dump (px logicos de ventana); escala = DPI de la ventana / 96.
  $g = [regex]::Match($dumpText, 'GEOM=([\d.]+),([\d.]+),([\d.]+),([\d.]+),([\d.]+)')
  if (-not $g.Success) { throw 'el dump no trae GEOM (compilar con --features test-hooks actual)' }
  $ci = [Globalization.CultureInfo]::InvariantCulture
  $v = 1..5 | ForEach-Object { [double]::Parse($g.Groups[$_].Value, $ci) }
  $sc = [M]::GetDpiForWindow($script:hwnd) / 96.0; if ($sc -le 0) { $sc = 1.0 }
  $o = New-Object M+PT; [void][M]::ClientToScreen($script:hwnd, [ref]$o)
  $cw = $v[2] * $sc; $ch = $v[3] * $sc
  return @([int]($o.x + ($v[0] + $v[4]) * $sc + ($col + 0.5) * $cw), [int]($o.y + ($v[1] + $v[4]) * $sc + ($row + 0.5) * $ch), $cw, $ch)
}
function MouseTo($x, $y) { [void][M]::SetCursorPos($x, $y); Pause 40 }
function Click($x, $y, $n = 1) { MouseTo $x $y; for ($i = 0; $i -lt $n; $i++) { [M]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Pause 20; [M]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Pause 40 } }
function Drag($x0, $y0, $x1, $y1, [switch]$shift) {
  if ($shift) { [M]::keybd_event(0x10, 0, 0, [UIntPtr]::Zero); Pause 50 }
  MouseTo $x0 $y0; [M]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Pause 60
  $steps = 8; for ($i = 1; $i -le $steps; $i++) { MouseTo ([int]($x0 + ($x1 - $x0) * $i / $steps)) ([int]($y0 + ($y1 - $y0) * $i / $steps)); Pause 20 }
  Pause 60; [M]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Pause 150
  if ($shift) { [M]::keybd_event(0x10, 0, 2, [UIntPtr]::Zero); Pause 50 }
}
function Wheel($x, $y, $delta) { MouseTo $x $y; [M]::mouse_event(0x800, 0, 0, $delta, [UIntPtr]::Zero); Pause 150 }
function Focus-App { Set-AppForeground $script:hwnd }
function Catv([string]$what, [scriptblock]$inject) {
  # captura con `cat -v` lo que la app envia a la PTY mientras se ejecuta $inject; devuelve el texto
  W 'clear; stty -echo -icanon -icrnl -ixon\r'; Pause 300; W ($what + '\r'); Pause 500
  Focus-App; & $inject; Pause 600
  $d = (Dump 'catv') -replace "`n", ''
  W '\x03'; Pause 300; W 'stty sane\r'; Pause 300
  return $d
}

# --- arranque
wsl.exe -d Ubuntu -- bash -c "tmux -L $Socket kill-server 2>/dev/null; true"
# compat.ps1 conduce la app por --remote-file: exige el build `cargo.exe build --release -p agm-app --features test-hooks`.
$exeBytes = [IO.File]::ReadAllBytes($Exe)
if ([Text.Encoding]::GetEncoding(28591).GetString($exeBytes).IndexOf('AGM_TEST_SCRIPT') -lt 0) { "FAIL: $Exe no contiene los ganchos de test (compilar con --features test-hooks)"; exit 1 }
$exeBytes = $null
$a = @('--cmd', 'bash', '--cwd', '/tmp', '--remote-file', $cf, '--socket', $Socket, '--session', "$Socket-0")
if (-not $Tmux) { $a += '--no-tmux' }
# Aislamiento (story 16): estado Y log de prueba. La app escribe en %LOCALAPPDATA%\agm\logs\agm.log y en AGM_STATE_DIR; ambos van a una
# carpeta temporal de prueba y el entorno real se restaura justo tras lanzar la app (wsl.exe y el resto ven el LOCALAPPDATA real).
$TestRoot = Join-Path $env:TEMP 'agm-test-compat'
$realLog = Join-Path $env:LOCALAPPDATA 'agm\logs\agm.log'
$realHash = if (Test-Path $realLog) { (Get-FileHash $realLog -Algorithm SHA256).Hash } else { 'ausente' }
$envBak = @{ S = $env:AGM_STATE_DIR; L = $env:LOCALAPPDATA }
New-Item -ItemType Directory -Force "$TestRoot\state", "$TestRoot\la" | Out-Null
$env:AGM_STATE_DIR = "$TestRoot\state"; $env:LOCALAPPDATA = "$TestRoot\la"
$p = Start-Process $Exe -ArgumentList $a -PassThru
$env:AGM_STATE_DIR = $envBak.S; $env:LOCALAPPDATA = $envBak.L
$Error.Clear()
try {
  $script:hwnd = [IntPtr]::Zero
  $script:hwnd = Get-AppWindow $p 15000
  Pause 5000; Focus-App   # lanza con diagnostico si no se logra el primer plano
  W 'PS1=\x27$ \x27; clear\r'; Pause 500

  if (Want 'color') {
    W 'clear; printf "\\e[38;2;255;100;0mTRUECOLOR\\e[0m \\e[48;2;0;120;255m  AZUL  \\e[0m \\e[38;5;196mIDX196\\e[0m\\n"\r'; Pause 600
    Shot 'color'; Check 'color verdadero (ver PNG color)' $true '(visual)'
  }
  if (Want 'altscreen') {
    W 'clear; echo MAIN_MARK\r'; Pause 600; W 'less /etc/os-release\r'; Pause 1000
    $d = Dump 'alt-less'; Check 'less entra en pantalla alterna' ($d -match 'ALT_SCREEN=true') ; Check 'less pinta contenido' ($d -match 'PRETTY_NAME|NAME=')
    Shot 'alt-less'
    W 'q'; Pause 800
    $d = Dump 'alt-tras-q'; Check 'al salir no quedan restos de less' (($d -match 'MAIN_MARK') -and ($d -notmatch 'PRETTY_NAME')) ; if ($Tmux) { 'INFO tmux mantiene ALT_SCREEN=true con su propia pantalla; se comprueba por contenido' }
  }
  if (Want 'less') {
    # less con fichero largo: el contenido debe empezar en la fila 0 y la barra ':' en la ultima
    W 'clear; seq 1 300 > /tmp/agm06-seq.txt; less /tmp/agm06-seq.txt\r'; Pause 1200
    $d = Dump 'less-top'; $rows = ($d -split "`n"); $sz = [regex]::Match($d, 'SIZE=\d+x(\d+)').Groups[1].Value
    $body = $rows[7..($rows.Count - 1)]
    $first = ($body | Select-Object -First 1); $lastIdx = -1; for ($i = 0; $i -lt [int]$sz; $i++) { if ($body[$i].Trim() -ne '') { $lastIdx = $i } }
    Check 'less: primera fila = 1 (sin desplazamiento)' ($first.Trim() -eq '1') "primera='$($first.Trim())'"
    Check 'less: barra de estado en la ultima fila' (($lastIdx -eq ([int]$sz - 1)) -and ($body[$lastIdx] -match 'agm06-seq')) "ultima fila con texto=$lastIdx de $sz"
    Shot 'less-top'
    W ' '; Pause 600; $d = Dump 'less-pgdn'; Check 'less: avanza una pagina' ($d -match '\n4[0-9]\n')
    W 'q'; Pause 600
  }
  if (Want 'mouse') {
    $d = Catv 'printf "\\e[?1000h\\e[?1002h\\e[?1006h"; cat -v' { $d0 = Dump 'm0'; $xy = CellXY $d0 10 5; Click $xy[0] $xy[1]; Wheel $xy[0] $xy[1] 120; Wheel $xy[0] $xy[1] -120; Drag $xy[0] $xy[1] ($xy[0] + 60) $xy[1] }
    W 'printf "\\e[?1000l\\e[?1002l\\e[?1006l"\r'; Pause 300
    Check 'raton SGR: clic (^[[<0;11;6M / m)' (($d -match '\^\[\[<0;11;6M') -and ($d -match '\^\[\[<0;11;6m')) ; Check 'raton SGR: rueda <64 / <65' (($d -match '<64;') -and ($d -match '<65;')); Check 'raton SGR: arrastre <32' ($d -match '<32;')
  }
  if (Want 'paste') {
    Set-Clipboard -Value ("hola" + "`r`n" + "mundo")
    $d = Catv 'printf "\\e[?2004h"; cat -v' { Tap 0x2F -mods @($CTRL, $SHIFT) }
    W 'printf "\\e[?2004l"\r'; Pause 300
    Check 'pegado entre corchetes ^[[200~...^[[201~ una vez' (($d -match '\^\[\[200~hola\^Mmundo\^\[\[201~') -and (([regex]::Matches($d, '200~')).Count -eq 1))
  }
  if (Want 'focus') {
    $d = Catv 'printf "\\e[?1004h"; cat -v' { [void][FG]::Force([M]::GetShellWindow(), 1); Pause 600; Focus-App; Pause 400 }
    W 'printf "\\e[?1004l"\r'; Pause 300
    Check 'foco DEC 1004: ^[[O al perder y ^[[I al ganar' (($d -match '\^\[\[O') -and ($d -match '\^\[\[I'))
  }
  if (Want 'keys') {
    $d = Catv 'cat -v' { Tap 0x1C -mods @($SHIFT); Tap 0x0E; Tap 0x1C; Tap 0x0F -mods @($SHIFT); Tap 0x48 -ext; Tap 0x39 }
    Check 'teclas: Shift+Enter = ESC CR (^[^M), Backspace = DEL (^?), Shift+Tab = ESC[Z, Up = ESC[A' (($d -match '\^\[\^M') -and ($d -match '\^\?') -and ($d -match '\^\[\[Z') -and ($d -match '\^\[\[A'))
  }
  if (Want 'sync') {
    # DEC 2026: se retiene hasta ESC[?2026l o hasta el timeout, y la app REPINTA al vencer aunque no llegue mas salida
    W 'clear; printf "\\e[?2026hSYNC_VISIBLE_AFTER_TIMEOUT"; sleep 20\r'; Pause 100
    $d1 = Dump 'sync-100ms'; Pause 900
    $d2 = Dump 'sync-1s'; Shot 'sync-1s'
    Check 'DEC 2026: contenido retenido al principio (informativo)' $true ("(100 ms: " + ($d1 -match 'SYNC_VISIBLE') + ")")
    Check 'DEC 2026: tras el timeout el contenido esta en la rejilla sin mas salida' ($d2 -match 'SYNC_VISIBLE_AFTER_TIMEOUT')
    W '\x03'; Pause 400
    W 'clear; printf "\\e[?2026hA\\e[?2026lB"\r'; Pause 400; $d = Dump 'sync-ok'; Check 'DEC 2026: cierre normal' ($d -match 'AB')
  }
  if (Want 'kitty') {
    $d = Catv 'printf "\\e[>1u\\e[?u"; cat -v' { Pause 300 }
    $m = [regex]::Match($d, 'MODE=([^\n]*)'); "INFO kitty: respuesta a CSI ? u en la PTY: " + ($(if ($d -match '\^\[\[\?\d+u') { 'si' } else { 'NO (ConPTY no reenvia CSI > u / CSI ? u)' })) + " ; modo=" + $m.Groups[1].Value
  }
  if (Want 'osc') {
    $d = Catv 'printf "\\e[c\\e]11;?\\a\\e[6n\\e[>c"; cat -v' { Pause 2000 }
    # con tmux, DA1/DA2 de la aplicacion las contesta tmux (su propio emulador); sin tmux las contesta agm
    Check 'DA1 respondido (^[[?...c)' ($d -match '\^\[\[\?[0-9;]+c'); Check 'DA2 respondido (^[[>...c)' ($d -match '\^\[\[>[0-9;]+c'); Check 'DSR/CPR respondido (^[[N;MR)' ($d -match '\^\[\[\d+;\d+R'); Check 'OSC 11 color de fondo (rgb:0c0c/0c0c/0c0c)' ($d -match 'rgb:0c0c/0c0c/0c0c')
    W 'clear; printf "\\e]52;c;%s\\a" $(printf copiadoOSC52 | base64)\r'; Pause 600
    Send "clip $OutDir\$tag-clip52.txt"; Pause 300; $c = Get-Content "$OutDir\$tag-clip52.txt" -Raw -ErrorAction Ignore
    Check 'OSC 52 (escritura) llega al portapapeles' ($c -eq 'copiadoOSC52') "('$c')"
  }
  if (Want 'wide') {
    $s = (UC 0x65E5, 0x672C, 0x8A9E) + ' ' + (UC 0x1F600) + ' ' + (UC 0xF1) + ' AB|'
    W 'clear\r'; Pause 300; Send ('type echo ' + "'" + $s + "'"); Pause 100; W '\r'; Pause 600
    $d = Dump 'wide'; Shot 'wide'
    Check 'UTF-8 ancho doble/emoji llega a la rejilla' ($d.Contains((UC 0x65E5)) -and $d.Contains((UC 0x1F600)) -and $d.Contains((UC 0xF1))) '(revisar PNG wide: alineacion de AB|)'
  }
  if (Want 'scrollback') {
    W 'clear; seq 1 400\r'; Pause 1500
    if (-not $Tmux) {
      Send 'scrollup 60'; Pause 400; $d1 = Dump 'sb1'
      Check 'scrollback: tras subir 60 lineas hay offset 60 y se ve historial (no el final)' (($d1 -match 'OFFSET=60') -and ($d1 -notmatch '\n400\n') -and ($d1 -match '\n3[0-4][0-9]\n')) ; Shot 'sb1'
      Tap 0x49 -ext -mods @($SHIFT); Pause 300; $d2 = Dump 'sb2'; Check 'Shift+RePag sube una pagina mas' ($d2 -match 'OFFSET=(\d+)' -and [int]$Matches[1] -gt 60)
      Tap 0x4F -ext -mods @($SHIFT); Pause 300; $d3 = Dump 'sb3'; Check 'Shift+Fin vuelve al final' ($d3 -match 'OFFSET=0')
      # la rueda sobre un shell sin modo raton tambien recorre el historial local
      $d0 = Dump 'sbw0'; $xy = CellXY $d0 10 10; Wheel $xy[0] $xy[1] 120; Wheel $xy[0] $xy[1] 120; Wheel $xy[0] $xy[1] 120; $dw = Dump 'sbw1'
      Check 'rueda del raton recorre el historial local' ($dw -match 'OFFSET=([1-9]\d*)') ; Send 'scrolldown 100'; Pause 200
    } else {
      # con tmux el historial vive en tmux (pantalla alterna): la rueda llega a tmux (modo raton) y entra en copy-mode
      $d0 = Dump 'sbw0'; $xy = CellXY $d0 10 10; for ($i = 0; $i -lt 20; $i++) { Wheel $xy[0] $xy[1] 120 }; Pause 300
      $d1 = Dump 'sb1'; Shot 'sb1'
      Check 'scrollback con tmux: la rueda muestra historial de tmux (no el final)' (($d1 -notmatch '\n400\n') -and ($d1 -match '\[\d+/\d+\]'))
      W 'q'; Pause 400
    }
  }
  if (Want 'select') {
    W 'clear; echo AAAA BBBB CCCC; echo linea dos; echo linea tres\r'; Pause 600
    $d = Dump 's0'; $xy = CellXY $d 0 1
    # fila de 'echo AAAA...' es la 0 (PS1 en la 0); localizar la fila con AAAA
    $rows = ($d -split "`n"); $idx = 0; for ($i = 0; $i -lt $rows.Count; $i++) { if ($rows[$i] -match '^AAAA BBBB CCCC') { $idx = $i - 7; break } }
    $xy0 = CellXY $d 0 $idx; $xy1 = CellXY $d 3 $idx
    if ($Tmux) { 'INFO con tmux (modo raton activo) el arrastre normal lo gestiona tmux y copia por OSC 52; la seleccion local es Shift+arrastre' }
    Drag $xy0[0] $xy0[1] ($xy1[0] + [int]($xy1[2] * 0.4)) $xy1[1] -shift:$Tmux
    $clip = [System.Windows.Forms.Clipboard]::GetText(); Check 'seleccion con raton: copia al soltar' ($clip -eq 'AAAA') "('$clip')"; Shot 'select'
    if (-not $Tmux) {
    Click $xy0[0] $xy0[1] 2; $clip = [System.Windows.Forms.Clipboard]::GetText(); Check 'doble clic: selecciona palabra' ($clip -eq 'AAAA') "('$clip')"
    Click $xy0[0] $xy0[1] 3; $clip = [System.Windows.Forms.Clipboard]::GetText(); Check 'triple clic: selecciona linea' ($clip.Trim() -eq 'AAAA BBBB CCCC') "('$clip')"
    }
    $d = Catv 'printf "\\e[?1000h\\e[?1006h"; cat -v' { $x = CellXY (Dump 'm1') 10 5; [M]::keybd_event(0x10, 0, 0, [UIntPtr]::Zero); Pause 50; Click $x[0] $x[1]; [M]::keybd_event(0x10, 0, 2, [UIntPtr]::Zero) }
    W 'printf "\\e[?1000l\\e[?1006l"\r'; Pause 300
    Check 'Shift+clic con modo raton activo NO se reenvia a la app (seleccion local)' ($d -notmatch '\^\[\[<\d+;11;6M')
    # Ctrl+Shift+C
    W 'clear; echo AAAA BBBB CCCC\r'; Pause 600; $d = Dump 's1'; $rows = ($d -split "`n"); for ($i = 0; $i -lt $rows.Count; $i++) { if ($rows[$i] -match '^AAAA BBBB CCCC') { $idx = $i - 7; break } }
    Send "sel 0 $idx 3 $idx"; Pause 200; Set-Clipboard -Value 'previo'; Tap 0x2E -mods @($CTRL, $SHIFT); Pause 200; $clip = [System.Windows.Forms.Clipboard]::GetText(); Check 'Ctrl+Shift+C copia la seleccion' ($clip.Length -gt 0 -and $clip -ne 'previo') "('$clip')"
  }
  if (Want 'resize') {
    W 'clear; seq 1 12; echo FIN_RESIZE\r'; Pause 500
    foreach ($sz in @(@(900, 600), @(1500, 900), @(1000, 700))) {
      [void][M]::SetWindowPos($script:hwnd, [IntPtr]::Zero, 50, 30, $sz[0], $sz[1], 0x14); Pause 1200
      $d = Dump ("rs-$($sz[0])"); $n = ([regex]::Matches($d, 'FIN_RESIZE')).Count
      Check "redimensionado a $($sz[0])x$($sz[1]): 'FIN_RESIZE' una sola vez" ($n -eq 1) "(n=$n, $([regex]::Match($d,'SIZE=\S+').Value))"
      Shot ("rs-$($sz[0])")
    }
  }
  if (Want 'lessresize') {
    # less abierto mientras se redimensiona: la barra de estado debe seguir en la ultima fila (sin desplazamiento)
    W 'clear; less /tmp/agm06-seq.txt\r'; Pause 1200
    foreach ($sz in @(@(900, 600), @(1500, 900), @(1000, 700))) {
      [void][M]::SetWindowPos($script:hwnd, [IntPtr]::Zero, 50, 30, $sz[0], $sz[1], 0x14); Pause 1500
      $d = Dump ("lrs-$($sz[0])"); $rows = ($d -split "`n"); $h = [int][regex]::Match($d, 'SIZE=\d+x(\d+)').Groups[1].Value
      $body = $rows[7..($rows.Count - 1)]; $lastIdx = -1; for ($i = 0; $i -lt $h; $i++) { if ($body[$i].Trim() -ne '') { $lastIdx = $i } }
      Check "less tras redimensionar a $($sz[0])x$($sz[1]): primera fila = 1 y barra en la ultima ($h filas)" (($body[0].Trim() -eq '1') -and ($lastIdx -eq $h - 1)) "(primera='$($body[0].Trim())', ultima con texto=$lastIdx)"
      Shot ("lrs-$($sz[0])")
    }
    W 'q'; Pause 600
  }
  if (Want 'close') {
    $t = Get-Date; [void]$p.CloseMainWindow(); $ok = $p.WaitForExit(5000); $ms = [int]((Get-Date) - $t).TotalMilliseconds
    Check 'cierre de ventana sin cuelgue' $ok "($ms ms)"
  }
} catch {
  $script:fails++; "FAIL [$tag] excepcion: $($_.Exception.Message)"
} finally {
  if ($p -and -not $p.HasExited) { Send 'quit'; Pause 1500; if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force } }
  wsl.exe -d Ubuntu -- bash -c "tmux -L $Socket kill-server 2>/dev/null; true"
}
# Errores no terminales (p. ej. un Check mal invocado) cuentan como FAIL: nunca "0 fallos" con excepciones impresas.
foreach ($e in $Error) { $script:fails++; "FAIL [$tag] error: $($e.Exception.Message)" }
$realHashAfter = if (Test-Path $realLog) { (Get-FileHash $realLog -Algorithm SHA256).Hash } else { 'ausente' }
if ($realHashAfter -ne $realHash) { $script:fails++; "FAIL [$tag] el log real $realLog cambio durante la prueba (antes $realHash, despues $realHashAfter; si la app real estaba abierta, no es de este script)" } else { "PASS [$tag] log real intacto (SHA256 $realHash)" }
"RESUMEN [$tag]: $script:fails fallos"
exit $script:fails
