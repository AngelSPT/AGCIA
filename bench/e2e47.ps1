<#
 e2e47.ps1 - e2e de la story 47 (operaciones de archivo del árbol) con ratón y teclado REALES sobre el build `--features test-hooks`.
 Estado aislado (-Root), socket tmux propio dev47e, helper del worktree AISLADO (AGM_HELPER_BIN=/tmp/dev47/agm-helper) y carpetas de
 prueba únicas; no toca estado, sockets, helper ni papelera ajenos (las entradas que se mandan a la papelera llevan «agm47-e2e» y
 se retiran al final por su nombre original).
   .\e2e47.ps1 -Exe <agcia.exe> -Root <dir> -Out <dir de capturas> [-Only 'A,B']
 Escenarios: A árbol Windows (copiar/cortar/pegar, F2, eliminar, menú, arrastrar, nuevo) · B árbol WSL · C entre proyectos
 · D foco (terminal/editor no pierden teclas) · E visor/editor (renombrar/mover/eliminar) · F teclas muertas/AltGr en el nombre
 · G helper antiguo (mensaje de reinstalar).
 Coordenadas = píxeles físicos relativos a la esquina de la ventana (misma convención que bench/e2e44.ps1; ventana 1216x808 a 100 %).
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out, [string]$Only = '', [string]$Helper = '/tmp/dev47/agm-helper')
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
$Sock = 'dev47e'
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
$ROW0 = 103; $ROWH = 24; $TX = 70
function RowY([int]$i) { $ROW0 + $ROWH * $i }
$Trash = New-Object System.Collections.Generic.List[string]

function Prep {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory "$Root\state", "$Root\local", $Out, "$Root\ProyW\dir1", "$Root\ProyW\dir2", "$Root\Ext" -Force | Out-Null
  [IO.File]::WriteAllText("$Root\ProyW\a.txt", "contenido A`n")
  [IO.File]::WriteAllText("$Root\ProyW\b.md", "contenido B`n")
  [IO.File]::WriteAllText("$Root\ProyW\dir1\x.txt", "x en dir1`n")
  [IO.File]::WriteAllText("$Root\ProyW\zeta.txt", "zeta nuevo`n")
  [IO.File]::WriteAllText("$Root\ProyW\dir2\zeta.txt", "zeta viejo`n")
  Wsl "rm -rf /tmp/dev47/proj; mkdir -p /tmp/dev47/proj/dir1 /tmp/dev47/proj/dir2; printf 'contenido LA\n' > /tmp/dev47/proj/la.txt; printf 'contenido LB\n' > /tmp/dev47/proj/lb.md; printf 'x\n' > /tmp/dev47/proj/dir1/lx.txt; printf 'zeta nuevo\n' > /tmp/dev47/proj/lzeta.txt; printf 'zeta viejo\n' > /tmp/dev47/proj/dir2/lzeta.txt" | Out-Null
  [IO.File]::WriteAllText("$Root\state\config.toml", "cmd = `"bash`"`nsocket = `"$Sock`"")
  Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
}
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
function Tabs-Count { @((Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json).tabs).Count }
function Wait-Path($p, [bool]$exists = $true, [int]$sec = 8) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt $sec) { if ((Test-Path -LiteralPath $p) -eq $exists) { return $true }; Start-Sleep -Milliseconds 150 }; return $false }
function Wait-WPath($p, [bool]$exists = $true, [int]$sec = 8) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt $sec) { $e = (Wsl "test -e '$p' && echo y || echo n") -eq 'y'; if ($e -eq $exists) { return $true }; Start-Sleep -Milliseconds 250 }; return $false }


# ------------------------------------------------------------------ contextos por plataforma
$W = @{ name = 'W'; tab = @(132, 52); root = "$Root\ProyW"; f = @('a.txt', 'b.md', 'zeta.txt') }
$L = @{ name = 'L'; tab = @(255, 52); root = '/tmp/dev47/proj'; f = @('la.txt', 'lb.md', 'lzeta.txt') }
function PPath($c, $rel) { if ($c.name -eq 'W') { Join-Path $c.root ($rel -replace '/', '\') } else { "$($c.root)/$rel" } }
function PExists($c, $rel) { if ($c.name -eq 'W') { Test-Path -LiteralPath (PPath $c $rel) } else { (Wsl "test -e '$(PPath $c $rel)' && echo y || echo n") -eq 'y' } }
function PWait($c, $rel, [bool]$e = $true, [int]$sec = 8) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt $sec) { if ((PExists $c $rel) -eq $e) { return $true }; Start-Sleep -Milliseconds 200 }; return $false }
function PHash($c, $rel) { if ($c.name -eq 'W') { Sha (PPath $c $rel) } else { WSha (PPath $c $rel) } }
function PRead($c, $rel) { if ($c.name -eq 'W') { ([IO.File]::ReadAllText((PPath $c $rel))).Trim() } else { (Wsl "cat '$(PPath $c $rel)'").Trim() } }
function PWrite($c, $rel, $txt) { if ($c.name -eq 'W') { [IO.File]::WriteAllText((PPath $c $rel), "$txt`n") } else { Wsl "printf '%s\n' '$txt' > '$(PPath $c $rel)'" | Out-Null } }
function PList($c) { if ($c.name -eq 'W') { Get-ChildItem -LiteralPath $c.root -Force | ForEach-Object { @{ n = $_.Name; d = [bool]$_.PSIsContainer } } } else { (Wsl "find '$($c.root)' -mindepth 1 -maxdepth 1 -printf '%y %f\n'") -split "`n" | Where-Object { $_ } | ForEach-Object { @{ n = $_.Substring(2); d = ($_[0] -eq 'd') } } } }
# Fila (0..) de un elemento de la raíz con TODAS las carpetas colapsadas (mismo orden que el árbol: carpetas primero, nombre en minúsculas, ordinal).
function RowIdx($c, $name) {
  $it = @(PList $c | Where-Object { $_.n -notlike '.agm-tmp*' })
  $keys = @($it | ForEach-Object { $(if ($_.d) { '0' } else { '1' }) + $_.n.ToLowerInvariant() + '|' + $_.n })
  $sorted = [string[]]$keys; [Array]::Sort($sorted, [StringComparer]::Ordinal)
  for ($i = 0; $i -lt $sorted.Count; $i++) { if ($sorted[$i].EndsWith("|$name")) { return $i } }
  -1
}
function RowAt($c, $name) { RowY (RowIdx $c $name) }
# Operación del menú contextual (clic derecho en la fila y clic en la entrada n-ésima): 0 Copiar 1 Cortar 2 Pegar 3 Renombrar 4 Eliminar 5 Nuevo archivo 6 Nueva carpeta.
function MenuOp($h, $c, $name, [int]$i) { $y = RowAt $c $name; Click $h $TX $y 'r' 500; Click $h ($TX + 40) ($y + 28 * $i + 14) 'l' 600 }
function Row($h, $c, $name, [string]$btn = 'l') { $y = RowAt $c $name; if ($y -lt $ROW0) { Fail "fila de $name no encontrada"; return }; Click $h $TX $y $btn }
function Tab($h, $c) { Click $h $c.tab[0] $c.tab[1] 'l' 900 }
function Clean-Trash {
  # Elimina de la Papelera SOLO las entradas cuyo nombre original contiene «agm47-e2e» (por su fichero $I) y las de mis carpetas de prueba.
  try {
    Get-ChildItem 'C:\$Recycle.Bin' -Force -Directory -ErrorAction Stop | ForEach-Object {
      Get-ChildItem $_.FullName -Force -Filter '$I*' -ErrorAction SilentlyContinue | ForEach-Object {
        $txt = [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($_.FullName))
        if ($txt -match 'agm47-e2e' -or $txt -match 'dev47-run') {
          $r = Join-Path $_.DirectoryName ('$R' + $_.Name.Substring(2))
          Remove-Item -LiteralPath $r -Recurse -Force -ErrorAction SilentlyContinue; Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
          Write-Host "papelera: retirada la entrada de $($txt.Substring(12) -replace '\0.*','')"
        }
      }
    }
  } catch { Write-Host "papelera: no se pudo limpiar: $_" }
}

# ------------------------------------------------------------------ A/B: operaciones del árbol (misma batería en Windows y WSL)
function Scen-Tree($c, $a) {
  $h = $a.h; $p = $a.p; $n = $c.name; $f1, $f2, $f3 = $c.f
  Tab $h $c
  Write-Host "== $n`: árbol =="
  Shot $p "$n-00-inicio"
  # S1 copiar y pegar en una carpeta
  $m = Mark; Row $h $c $f1; Key 'ctrl+c' 400
  Check "$n S1a Ctrl+C con el foco en el árbol copia" (Wait-Log 'arbol-ops: copiar' 3 $m) (Since $m)
  $m = Mark; Row $h $c 'dir1'; Key 'ctrl+v' 400
  Check "$n S1b Ctrl+V pega en la carpeta seleccionada" (Wait-Log 'Copiando OK' 10 $m) (Since $m)
  Check "$n S1c la copia existe con el mismo contenido (hash)" ((PWait $c "dir1/$f1") -and ((PHash $c "dir1/$f1") -eq (PHash $c $f1)))
  Check "$n S1d el origen no se tocó" (PExists $c $f1)
  Shot $p "$n-01-pegado"
  Row $h $c 'dir1'   # colapsa
  # S2 pegar donde ya existe: «copia»
  $stem = [IO.Path]::GetFileNameWithoutExtension($f1); $ext = [IO.Path]::GetExtension($f1)
  Row $h $c $f1; Key 'ctrl+c' 300; Row $h $c 'dir1'; Key 'ctrl+v' 400
  Check "$n S2 pegar sobre un nombre existente crea «copia» sin preguntar" (PWait $c "dir1/$stem copia$ext")
  Row $h $c 'dir1'
  # S3 cortar y pegar = mover (la fila se atenúa)
  $m = Mark; Row $h $c $f2; Key 'ctrl+x' 500; Shot $p "$n-02-cortado"
  Row $h $c 'dir2'; Key 'ctrl+v' 400
  Check "$n S3a cortar y pegar mueve" ((PWait $c "dir2/$f2") -and (PWait $c $f2 $false)) (Since $m)
  Row $h $c 'dir2'
  # S4 mover sobre un nombre existente: pregunta y reemplaza
  $m = Mark; Row $h $c $f3; Key 'ctrl+x' 300; Row $h $c 'dir2'; Key 'ctrl+v' 600
  Check "$n S4a mover sobre un nombre existente pregunta" (Wait-Log 'dialogo: Reemplazar' 6 $m) (Since $m)
  Shot $p "$n-03-reemplazar"
  $m = Mark; Key 'esc' 600
  Check "$n S4b Esc cancela: nada cambia" ((Wait-Log 'dialogo: elegido 0' 4 $m) -and (PExists $c $f3) -and ((PRead $c "dir2/$f3") -eq 'zeta viejo'))
  $m = Mark; Key 'ctrl+v' 500
  Check "$n S4c con el foco de vuelta en el árbol, Ctrl+V vuelve a preguntar" (Wait-Log 'dialogo: Reemplazar' 6 $m) (Since $m)
  Key 'tab' 200; $m = Mark; Key 'enter' 800
  Check "$n S4d Reemplazar sustituye y mueve" ((Wait-Log 'Moviendo OK' 8 $m) -and ((PRead $c "dir2/$f3") -eq 'zeta nuevo') -and (PWait $c $f3 $false)) (Since $m)
  Row $h $c 'dir2'
  # S5 renombrar con F2 (se selecciona el nombre sin la extensión) y validar
  Row $h $c $f1; Key 'f2' 500; Shot $p "$n-04-renombrar"
  Uni 'renombrado'; Key 'enter' 700
  Check "$n S5a F2 + nombre + Enter renombra (extensión conservada)" ((PWait $c 'renombrado.txt') -and (PWait $c $f1 $false))
  Key 'f2' 400; Key 'ctrl+a' 100; Uni 'dir1'; Shot $p "$n-05-nombre-duplicado"
  $m = Mark; Key 'enter' 500
  Check "$n S5b un nombre duplicado no se envía" (-not (Wait-Log 'arbol-ops: Renombrando' 2 $m))
  Key 'esc' 400
  Check "$n S5c Esc cancela sin renombrar" (PExists $c 'renombrado.txt')
  # S6 eliminar con confirmación
  $uniq = "agm47-e2e-$n-$([guid]::NewGuid().ToString('N').Substring(0, 8)).txt"
  PWrite $c $uniq 'borrame'
  if ($n -eq 'W') { $Trash.Add($uniq) }
  Start-Sleep -Milliseconds 1500
  $m = Mark; Row $h $c $uniq; Key 'delete' 700
  $log = Since $m
  Check "$n S6a Supr pide confirmación" ($log -match 'dialogo: Eliminar') $log
  if ($n -eq 'W') { Check "$n S6b en Windows el texto habla de la papelera" (($log -match 'papelera de Windows') -and ($log -notmatch 'definitivamente')) $log }
  else { Check "$n S6b en WSL el texto avisa del borrado definitivo" (($log -match 'definitivamente') -and ($log -match 'no se puede deshacer')) $log }
  Shot $p "$n-06-eliminar"
  $m = Mark; Key 'esc' 500
  Check "$n S6c Esc no elimina" ((PExists $c $uniq) -and (Wait-Log 'dialogo: elegido 0' 4 $m))
  Key 'delete' 600; Key 'tab' 200; $m = Mark; Key 'enter' 900
  Check "$n S6d confirmar elimina" ((PWait $c $uniq $false 10) -and (Wait-Log 'Eliminando OK' 6 $m)) (Since $m)
  # S7 menú contextual
  $y = RowAt $c 'renombrado.txt'
  $m = Mark; Click $h $TX $y 'r' 500
  Check "$n S7a clic derecho abre el menú sobre la fila" (Wait-Log 'menu abierto sobre Some\("renombrado.txt"\)' 4 $m) (Since $m)
  Shot $p "$n-07-menu-fila"
  $m = Mark; Key 'esc' 400
  Check "$n S7b Esc cierra el menú" (Wait-Log 'menu cerrado' 3 $m)
  Click $h $TX $y 'r' 400; $m = Mark; Click $h 700 500 'l' 400
  Check "$n S7c clic fuera cierra el menú" (Wait-Log 'menu cerrado' 3 $m)
  Click $h $TX $y 'r' 400; Key 'down' 150; $m = Mark; Key 'enter' 500
  Check "$n S7d teclado: ↓ Enter ejecuta «Cortar»" (Wait-Log 'menu: Cortar' 3 $m) (Since $m)
  # el menú de la raíz (clic derecho en el vacío): Pegar, Nuevo archivo, Nueva carpeta
  $blank = 420
  Click $h $TX $blank 'r' 400; Shot $p "$n-08-menu-raiz"
  $m = Mark; Click $h ($TX + 40) ($blank + 28 + 14) 'l' 600
  Check "$n S7e «Nuevo archivo» del menú de la raíz" (Wait-Log 'menu: Nuevo archivo' 3 $m)
  Shot $p "$n-09-nuevo-archivo"; Uni 'nuevo-e2e.txt'; Key 'enter' 800
  Check "$n S7f el archivo nuevo se crea y queda ordenado" (PWait $c 'nuevo-e2e.txt')
  Shot $p "$n-10-nuevo-creado"
  Click $h $TX $blank 'r' 400; $m = Mark; Click $h ($TX + 40) ($blank + 56 + 14) 'l' 600
  Check "$n S7g «Nueva carpeta»" (Wait-Log 'menu: Nueva carpeta' 3 $m)
  Uni 'carpeta-e2e'; Key 'enter' 800
  Check "$n S7h la carpeta nueva se crea" (PWait $c 'carpeta-e2e')
  Shot $p "$n-11-carpeta-creada"
  # Pegar desde el menú contextual sobre una carpeta (hay una copia de «renombrado.txt» en el portapapeles tras S7d? era Cortar: se pega = mueve)
  $m = Mark; Row $h $c 'dir2' 'r'; Click $h ($TX + 40) ((RowAt $c 'dir2') + 56 + 14) 'l' 800
  Check "$n S7i «Pegar» del menú sobre una carpeta mueve lo cortado" ((PWait $c 'dir2/renombrado.txt') -and (PWait $c 'renombrado.txt' $false)) (Since $m)
  Row $h $c 'dir2'
  # S8 arrastrar y soltar (mover; Ctrl = copiar)
  Row $h $c 'nuevo-e2e.txt' 'l'
  $src = RowAt $c 'nuevo-e2e.txt'; $dst = RowAt $c 'dir1'
  $m = Mark; Drag $h $TX $src $TX $dst
  Check "$n S8a arrastrar a una carpeta mueve" ((PWait $c 'dir1/nuevo-e2e.txt') -and (PWait $c 'nuevo-e2e.txt' $false)) (Since $m)
  Row $h $c 'dir1'
  PWrite $c 'drag-copia.txt' 'copiame'; Start-Sleep -Milliseconds 1500
  $src = RowAt $c 'drag-copia.txt'; $dst = RowAt $c 'carpeta-e2e'
  $m = Mark; Drag $h $TX $src $TX $dst -Ctrl
  Check "$n S8b Ctrl+arrastrar copia (el origen se queda)" ((PWait $c 'carpeta-e2e/drag-copia.txt') -and (PExists $c 'drag-copia.txt')) (Since $m)
  Shot $p "$n-12-tras-arrastrar"
  Row $h $c 'carpeta-e2e'
}

# ------------------------------------------------------------------ cola con progreso y cancelación
function Scen-Cancel($c, $a) {
  $h = $a.h; $p = $a.p; $n = $c.name
  Tab $h $c
  Write-Host "== $n`: progreso y cancelación =="
  if ($n -eq 'W') { & fsutil.exe file createnew (PPath $c 'big-e2e.bin') 2500000000 | Out-Null; $dd = "$Root\ProyW\dir2" } else { Wsl "truncate -s 2500M '$($c.root)/big-e2e.bin'" | Out-Null }
  Start-Sleep -Milliseconds 1500
  Row $h $c 'big-e2e.bin'; Key 'ctrl+c' 300
  $m = Mark; Row $h $c 'dir2'; Key 'ctrl+v' 1200
  Shot $p "$n-13-progreso"
  $tries = 0
  # «Cancelar» está en el pie del árbol: borde inferior del panel (barra de estado 24 px) menos una fila
  Click $h 215 758 'l' 700
  $ok = Wait-Log 'arbol-ops: cancelar' 4 $m
  Check "$n S9a clic en «Cancelar» cancela la copia" $ok (Since $m)
  Check "$n S9b la cancelación se informa" (Wait-Log 'Operación cancelada|cancelada' 10 $m) (Since $m)
  Start-Sleep -Milliseconds 1000
  Shot $p "$n-14-cancelada"
  $left = @(PList $c | Where-Object { $_.n -like '.agm-tmp*' }).Count
  Check "$n S9c sin temporales en la raíz" ($left -eq 0)
  if ($n -eq 'W') { $tmp = @(Get-ChildItem "$Root\ProyW\dir2" -Force | Where-Object { $_.Name -like '.agm-tmp*' }).Count } else { $tmp = [int](Wsl "ls -A '$($c.root)/dir2' | grep -c agm-tmp") }
  Check "$n S9d sin temporales en el destino ni archivo truncado" ($tmp -eq 0 -and -not (PExists $c 'dir2/big-e2e.bin'))
  Row $h $c 'dir2'
  if ($n -eq 'W') { Remove-Item -LiteralPath (PPath $c 'big-e2e.bin') -Force } else { Wsl "rm -f '$($c.root)/big-e2e.bin'" | Out-Null }
}

# ------------------------------------------------------------------ C: entre proyectos
function Scen-Cross($a) {
  $h = $a.h; $p = $a.p
  Write-Host '== C: copiar y mover entre proyectos (WSL <-> Windows) =='
  PWrite $L 'xp-l.txt' 'de WSL a Windows'; PWrite $W 'xp-w.txt' 'de Windows a WSL'
  $tag = "agm47-e2e-xpw-$([guid]::NewGuid().ToString('N').Substring(0, 6)).txt"; PWrite $W $tag 'cortar W a L'; $Trash.Add($tag)
  Start-Sleep -Milliseconds 1500
  # WSL -> Windows (copiar)
  Tab $h $L; Row $h $L 'xp-l.txt'; Key 'ctrl+c' 300
  Tab $h $W; Row $h $W 'zeta.txt'   # un archivo de la raíz: pegar va a la raíz
  $m = Mark; Key 'ctrl+v' 600
  Check 'C1 WSL -> Windows: copiar y pegar entre pestañas (hash igual)' ((PWait $W 'xp-l.txt') -and ((PHash $W 'xp-l.txt') -eq (PHash $L 'xp-l.txt'))) (Since $m)
  # Windows -> WSL (copiar)
  Row $h $W 'xp-w.txt'; Key 'ctrl+c' 300
  Tab $h $L; Row $h $L 'lzeta.txt'; $m = Mark; Key 'ctrl+v' 800
  Check 'C2 Windows -> WSL: copiar y pegar (hash igual)' ((PWait $L 'xp-w.txt') -and ((PHash $L 'xp-w.txt') -eq (PHash $W 'xp-w.txt'))) (Since $m)
  # Windows -> WSL (cortar): el origen se borra solo tras copiar bien (a la papelera)
  Tab $h $W; Row $h $W $tag; Key 'ctrl+x' 300
  Tab $h $L; Row $h $L 'lzeta.txt'; $m = Mark; Key 'ctrl+v' 900
  Check 'C3 Windows -> WSL cortar: llega al destino y el origen desaparece' ((PWait $L $tag) -and (PWait $W $tag $false 10) -and ((PRead $L $tag) -eq 'cortar W a L')) (Since $m)
  Shot $p 'C-entre-proyectos'
  # WSL -> Windows (cortar)
  PWrite $L 'xp-corta.txt' 'cortar L a W'; Start-Sleep -Milliseconds 1500
  Row $h $L 'xp-corta.txt'; Key 'ctrl+x' 300
  Tab $h $W; Row $h $W 'zeta.txt'; $m = Mark; Key 'ctrl+v' 900
  Check 'C4 WSL -> Windows cortar: llega y el origen se borra' ((PWait $W 'xp-corta.txt') -and (PWait $L 'xp-corta.txt' $false 10)) (Since $m)
}

# ------------------------------------------------------------------ D: foco (las teclas del terminal y del editor siguen siendo suyas)
function Scen-Focus($a) {
  $h = $a.h; $p = $a.p
  Write-Host '== D: foco =='
  Tab $h $L
  $s = ((Sessions) -split "`n" | Where-Object { $_ -like '*proj*' } | Select-Object -First 1)
  if (-not $s) { $s = ((Sessions) -split "`n" | Select-Object -Last 1) }
  # algo copiado en el portapapeles de archivos, para detectar un Ctrl+V que actúe donde no debe
  Row $h $L 'lb.md'; Key 'ctrl+c' 300
  $m = Mark
  Click $h 700 400 'l' 500   # terminal
  Uni 'sleep 41'; Key 'enter' 600
  $vivo = [int](Wsl "pgrep -fc 'sleep 41' || true")
  Key 'ctrl+c' 900
  $despues = [int](Wsl "pgrep -fc '^sleep 41' || true")
  Check 'D1 Ctrl+C con el foco en el terminal interrumpe el proceso (llega a la shell)' (($vivo -ge 1) -and ($despues -eq 0)) "antes=$vivo despues=$despues"
  Shot $p 'D-terminal'
  Uni 'echo abc'; Key 'ctrl+x' 200; Key 'f2' 200; Key 'delete' 200; Key 'ctrl+v' 400
  Check 'D2 Ctrl+X, F2, Supr y Ctrl+V en el terminal no activan el árbol (sin diálogos ni operaciones)' (-not ((Since $m) -match 'arbol-ops')) (Since $m)
  Key 'ctrl+u' 200
  # editor: abrir un archivo, editar y probar las mismas teclas
  PWrite $L 'ed-e2e.txt' 'uno'; Start-Sleep -Milliseconds 1500
  Row $h $L 'ed-e2e.txt'; Start-Sleep -Milliseconds 800
  Click $h 700 300 'l' 400; Key 'ctrl+e' 800
  $m = Mark
  Uni 'XY'; Key 'ctrl+a' 200; Key 'ctrl+c' 200; Key 'ctrl+v' 300; Key 'delete' 200; Key 'f2' 300
  Check 'D3 en el editor, Ctrl+A/C/V, Supr y F2 no activan el árbol' (-not ((Since $m) -match 'arbol-ops')) (Since $m)
  Check 'D4 el archivo del árbol no se tocó (sigue existiendo)' (PExists $L 'ed-e2e.txt')
  Shot $p 'D-foco-editor'
  Key 'ctrl+s' 800
  Key 'esc' 400
}

# ------------------------------------------------------------------ E: visor/editor sincronizado con renombrar / mover / eliminar
function Scen-Editor($a) {
  $h = $a.h; $p = $a.p; $c = $W
  Write-Host '== E: sincronía con el editor =='
  Tab $h $W
  PWrite $W 'ed1-e2e.txt' 'original uno'; PWrite $W 'ed2-e2e.txt' 'original dos'; PWrite $W 'ed3-e2e.txt' 'original tres'
  Start-Sleep -Milliseconds 1500
  # E1 renombrar con cambios sin guardar: guarda en la ruta nueva
  Row $h $W 'ed1-e2e.txt'; Start-Sleep -Milliseconds 800
  Click $h 700 300 'l' 400; Key 'ctrl+e' 900; Key 'ctrl+end' 200; Uni 'EDITADO'
  MenuOp $h $W 'ed1-e2e.txt' 3; Key 'ctrl+a' 100; Uni 'ed1-renombrado.txt'
  $m = Mark; Key 'enter' 900
  Check 'E1a renombrar el archivo abierto actualiza la ruta del editor' ((Wait-Log 'renombrado o movido desde el arbol' 6 $m) -and (PWait $W 'ed1-renombrado.txt')) (Since $m)
  Click $h 700 300 'l' 300; Key 'ctrl+s' 1200
  Check 'E1b Ctrl+S guarda en la ruta NUEVA con el texto sin guardar (sin pérdida)' ((PRead $W 'ed1-renombrado.txt') -match 'EDITADO') (PRead $W 'ed1-renombrado.txt')
  Check 'E1c no reaparece el nombre antiguo' (-not (PExists $W 'ed1-e2e.txt'))
  Shot $p 'E1-renombrado'
  # E2 eliminar el archivo abierto CON cambios sin guardar: se conserva el texto, «sin archivo»
  Row $h $W 'ed2-e2e.txt'; Start-Sleep -Milliseconds 800
  Click $h 700 300 'l' 400; Key 'ctrl+e' 900; Key 'ctrl+end' 200; Uni 'PERDER-NO'
  $tr = "agm47-e2e-del-$([guid]::NewGuid().ToString('N').Substring(0, 6)).txt"
  $m = Mark; MenuOp $h $W 'ed2-e2e.txt' 4; Key 'tab' 200; Key 'enter' 1200
  Check 'E2a eliminar con cambios sin guardar: el editor lo conserva y avisa «Sin archivo»' ((Wait-Log 'editor: error: Sin archivo' 6 $m) -and (PWait $W 'ed2-e2e.txt' $false)) (Since $m)
  Shot $p 'E2-sin-archivo'
  Click $h 700 300 'l' 300; Key 'ctrl+s' 1000
  Shot $p 'E2b-guardar-recrea'
  # el guardado pregunta (conflicto): Sobrescribir recrea el archivo con el texto
  Key 'right' 200; Key 'right' 200; Key 'enter' 1200
  Check 'E2b guardar y «Sobrescribir» recrea el archivo con el texto conservado' ((PWait $W 'ed2-e2e.txt' $true 6) -and ((PRead $W 'ed2-e2e.txt') -match 'PERDER-NO')) ((Since $m))
  $Trash.Add('ed2-e2e.txt')
  # E3 eliminar el archivo abierto SIN cambios: el visor se cierra
  Row $h $W 'ed3-e2e.txt'; Start-Sleep -Milliseconds 900
  $m = Mark; MenuOp $h $W 'ed3-e2e.txt' 4; Key 'tab' 200; Key 'enter' 1200
  $st = Get-Content "$Root\state\state.json" -Raw | ConvertFrom-Json
  Shot $p 'E3-visor-cerrado'
  Check 'E3 eliminar el archivo abierto sin cambios cierra el visor (la pestaña ya no guarda ese archivo)' (-not ((@($st.tabs) | Where-Object { $_.file -like '*ed3-e2e*' }).Count)) (($st.tabs | ForEach-Object { $_.file }) -join ';')
  $Trash.Add('ed3-e2e.txt')
}

# ------------------------------------------------------------------ F: teclas muertas y AltGr (distribución española) en el nombre
function Scen-Dead($a) {
  $h = $a.h; $p = $a.p
  Write-Host '== F: teclas muertas / AltGr en el nombre (distribución 040A) =='
  Tab $h $L
  PWrite $L 'muerta-e2e.txt' 'x'; Start-Sleep -Milliseconds 1500
  $pid2 = 0; $tid = [In47]::GetWindowThreadProcessId($h, [ref]$pid2); $orig = [In47]::GetKeyboardLayout($tid)
  try {
    $lay = [In47]::LoadKeyboardLayout('0000040A', 0)
    [void][In47]::PostMessage($h, 0x50, [IntPtr]::Zero, $lay); Start-Sleep -Milliseconds 600
    Set-AppForeground $h
    Row $h $L 'muerta-e2e.txt'; Key 'f2' 500; Key 'ctrl+a' 100
    Tap 0x28; Tap 0x1E            # ´ + a -> á
    Tap 0x27                       # ñ
    Tap 0x03 -altgr                # AltGr+2 -> @
    Tap 0x28 -mods @(0x2A); Tap 0x16   # ¨ + u -> ü
    Tap 0x28; Tap 0x39             # ´ + espacio -> ´
    Shot $p 'F-nombre-muertas'
    Key 'enter' 900
    $names = (Wsl "ls -1 '$($L.root)'")
    Check 'F1 teclas muertas y AltGr componen «áñ@ü´» en el nombre (una sola vez cada una)' ($names -match 'áñ@ü´') $names
    Check 'F2 nada llegó a la shell del terminal' (-not ((Pane ((Sessions) -split "`n" | Select-Object -First 1)) -match 'áñ'))
  } finally {
    if ($orig -ne [IntPtr]::Zero) { [void][In47]::PostMessage($h, 0x50, [IntPtr]::Zero, $orig); Start-Sleep -Milliseconds 400 }
  }
}

try {
  Prep
  $env2 = @{}
  $sel = if ($Only) { $Only -split ',' } else { @('A', 'B', 'H', 'C', 'D', 'E', 'F', 'G') }
  if ($sel | Where-Object { $_ -in 'A', 'B', 'C', 'D', 'E', 'F', 'H' }) {
    $a = Start-App @("$Root\ProyW", '/tmp/dev47/proj')
    Check 'la ventana tiene el foco de primer plano' ([FG]::GetForegroundWindow() -eq $a.h)
    Start-Sleep -Seconds 2
    Shot $a.p '00-arranque'
    if ($sel -contains 'A') { Scen-Tree $W $a }
    if ($sel -contains 'B') { Scen-Tree $L $a }
    if ($sel -contains 'H') { Scen-Cancel $W $a; Scen-Cancel $L $a }
    if ($sel -contains 'C') { Scen-Cross $a }
    if ($sel -contains 'D') { Scen-Focus $a }
    if ($sel -contains 'E') { Scen-Editor $a }
    if ($sel -contains 'F') { Scen-Dead $a }
    Stop-App $a
  }
  if ($sel -contains 'G') {
    Write-Host '== G: helper instalado sin la feature fsops (mensaje de reinstalar) =='
    Prep
    $a = Start-App @('/tmp/dev47/proj') @{ AGM_HELPER_BIN = '' }
    # sin AGM_HELPER_BIN: se usa el helper INSTALADO del usuario (anterior a la story 46)
    Row $a.h $L 'la.txt'; Key 'ctrl+c' 300; Row $a.h $L 'dir1'; $m = Mark; Key 'ctrl+v' 1500
    Shot $a.p 'G-helper-antiguo'
    $t = Since $m
    Write-Host "     log: $($t -replace "`n", ' | ')"
    Check 'G1 con un helper sin fsops el árbol avisa de reinstalarlo (o la operación funciona si ya está reinstalado)' (($t -match 'reinst') -or ($t -match 'Copiando OK')) $t
    Stop-App $a
  }
} finally {
  Clean-Trash
  Write-Host "FALLOS: $fails"
}
exit $fails
