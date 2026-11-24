<#
 e2e48.ps1 - e2e de la story 48 (operaciones de archivo del árbol) con ratón y teclado REALES sobre el build `--features test-hooks`.
 Estado aislado (-Root), socket tmux propio dev48e, helper del worktree AISLADO (AGM_HELPER_BIN=/tmp/dev48/agm-helper) y carpetas de
 prueba únicas; no toca estado, sockets, helper ni papelera ajenos (las entradas que se mandan a la papelera llevan «agm48-e2e» y
 se retiran al final por su nombre original).
   .\e2e48.ps1 -Exe <agcia.exe> -Root <dir> -Out <dir de capturas> [-Only 'A,B']
 Escenarios: A árbol Windows (copiar/cortar/pegar, F2, eliminar, menú, arrastrar, nuevo) · B árbol WSL · C entre proyectos
 · D foco (terminal/editor no pierden teclas) · E visor/editor (renombrar/mover/eliminar) · F teclas muertas/AltGr en el nombre
 · G helper antiguo (mensaje de reinstalar).
 Coordenadas = píxeles físicos relativos a la esquina de la ventana (misma convención que bench/e2e44.ps1; ventana 1216x808 a 100 %).
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out, [string]$Only = '', [string]$Helper = '/tmp/dev48/agm-helper')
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
$Sock = 'dev48e'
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
  Wsl "rm -rf /tmp/dev48/proj; mkdir -p /tmp/dev48/proj/dir1 /tmp/dev48/proj/dir2; printf 'contenido LA\n' > /tmp/dev48/proj/la.txt; printf 'contenido LB\n' > /tmp/dev48/proj/lb.md; printf 'x\n' > /tmp/dev48/proj/dir1/lx.txt; printf 'zeta nuevo\n' > /tmp/dev48/proj/lzeta.txt; printf 'zeta viejo\n' > /tmp/dev48/proj/dir2/lzeta.txt" | Out-Null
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
$L = @{ name = 'L'; tab = @(255, 52); root = '/tmp/dev48/proj'; f = @('la.txt', 'lb.md', 'lzeta.txt') }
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
  # Elimina de la Papelera SOLO las entradas cuyo nombre original contiene «agm48-e2e» (por su fichero $I) y las de mis carpetas de prueba.
  try {
    Get-ChildItem 'C:\$Recycle.Bin' -Force -Directory -ErrorAction Stop | ForEach-Object {
      Get-ChildItem $_.FullName -Force -Filter '$I*' -ErrorAction SilentlyContinue | ForEach-Object {
        $txt = [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($_.FullName))
        if ($txt -match 'agm48-e2e' -or $txt -match 'dev48-run') {
          $r = Join-Path $_.DirectoryName ('$R' + $_.Name.Substring(2))
          Remove-Item -LiteralPath $r -Recurse -Force -ErrorAction SilentlyContinue; Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
          Write-Host "papelera: retirada la entrada de $($txt.Substring(12) -replace '\0.*','')"
        }
      }
    }
  } catch { Write-Host "papelera: no se pudo limpiar: $_" }
}


# ------------------------------------------------------------------ utilidades del portapapeles de Windows (procesos STA aparte)
# Portapapeles «como el del Explorador»: CF_HDROP + Preferred DropEffect (1 copiar, 2 mover), persistido al salir.
$ClipSet = "$Root\clipset.ps1"; $ClipGet = "$Root\clipget.ps1"; $PasteInto = "$Root\pasteinto.ps1"; $DragSrc = "$Root\dragsrc.ps1"
function Write-Helpers {
  Set-Content $ClipSet -Encoding UTF8 -Value @'
param([string]$Paths, [int]$Effect = 1)
Add-Type -AssemblyName System.Windows.Forms
$c = New-Object System.Collections.Specialized.StringCollection
foreach ($p in ($Paths -split '\|')) { [void]$c.Add($p) }
$d = New-Object System.Windows.Forms.DataObject
$d.SetFileDropList($c)
$ms = New-Object IO.MemoryStream(, [byte[]]@($Effect, 0, 0, 0))
$d.SetData('Preferred DropEffect', $ms)
[System.Windows.Forms.Clipboard]::SetDataObject($d, $true)
'@
  Set-Content $ClipGet -Encoding UTF8 -Value @'
Add-Type -AssemblyName System.Windows.Forms
$l = [System.Windows.Forms.Clipboard]::GetFileDropList()
$e = [System.Windows.Forms.Clipboard]::GetData('Preferred DropEffect')
$eff = -1
if ($e -is [IO.MemoryStream]) { $b = $e.ToArray(); if ($b.Length -ge 4) { $eff = [BitConverter]::ToInt32($b, 0) } }
Write-Output "EFFECT=$eff"
foreach ($p in $l) { Write-Output "PATH=$p" }
'@
  # El «pegar» REAL del Explorador (verbo paste de la carpeta destino).
  Set-Content $PasteInto -Encoding UTF8 -Value @'
param([string]$Dir)
$s = New-Object -ComObject Shell.Application
$s.NameSpace($Dir).Self.InvokeVerb('paste')
Start-Sleep -Seconds 3
'@
  # Fuente de arrastre OLE real (como el Explorador): una ventana con una etiqueta que lanza DoDragDrop con CF_HDROP.
  Set-Content $DragSrc -Encoding UTF8 -Value @'
param([string]$Paths, [int]$X, [int]$Y)
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.Location = New-Object Drawing.Point($X, $Y); $f.Size = New-Object Drawing.Size(220, 70); $f.TopMost = $true; $f.ShowInTaskbar = $false
$l = New-Object System.Windows.Forms.Label; $l.Dock = 'Fill'; $l.Text = 'ARRASTRAR'; $l.BackColor = [Drawing.Color]::Orange; $l.TextAlign = 'MiddleCenter'
$l.Add_MouseDown({
  $c = New-Object System.Collections.Specialized.StringCollection
  foreach ($p in ($Paths -split '\|')) { [void]$c.Add($p) }
  $d = New-Object System.Windows.Forms.DataObject; $d.SetFileDropList($c)
  [void]$l.DoDragDrop($d, [System.Windows.Forms.DragDropEffects]::Copy -bor [System.Windows.Forms.DragDropEffects]::Move)
})
$f.Controls.Add($l)
[System.Windows.Forms.Application]::Run($f)
'@
}
function ExtClip([string[]]$paths, [int]$effect = 1) { & powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -File $ClipSet -Paths ($paths -join '|') -Effect $effect | Out-Null; Start-Sleep -Milliseconds 400 }
function ReadClip { (& powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -File $ClipGet) -join "`n" }
function ExplorerPaste([string]$dir) { & powershell.exe -STA -NoProfile -ExecutionPolicy Bypass -File $PasteInto -Dir $dir | Out-Null }
function DirHash([string]$d) { (Get-ChildItem -LiteralPath $d -Recurse -File | ForEach-Object { '.' + $_.FullName.Substring($d.Length).Replace('\', '/') + ':' + (Get-FileHash -LiteralPath $_.FullName).Hash.ToLower() } | Sort-Object) -join ';' }
function WDirHash([string]$d) { ((Wsl "cd '$d' && find . -type f -print0 | xargs -0 sha256sum") -split "`n" | Where-Object { $_ } | ForEach-Object { $_.Substring(66) + ':' + $_.Substring(0, 64) } | Sort-Object) -join ';' }
$ExtDir = "$Root\Ext"

function Prep-Ext {
  New-Item -ItemType Directory "$ExtDir\carp\sub" -Force | Out-Null
  [IO.File]::WriteAllText("$ExtDir\ext-a.txt", "archivo externo A ñandú`n")
  [IO.File]::WriteAllText("$ExtDir\carp\uno.txt", "uno`n")
  [IO.File]::WriteAllText("$ExtDir\carp\sub\dos.txt", "dos con espacios y ñ`n")
  [IO.File]::WriteAllText("$ExtDir\ext cut.txt", "para cortar desde fuera`n")
  [IO.File]::WriteAllText("$ExtDir\ext-drag.txt", "para arrastrar`n")
  New-Item -ItemType Directory "$ExtDir\carp-drag\sub" -Force | Out-Null
  [IO.File]::WriteAllText("$ExtDir\carp-drag\d1.txt", "d1`n")
  [IO.File]::WriteAllText("$ExtDir\carp-drag\sub\d2.txt", "d2`n")
}
function Done-Dir($c, $rel) { if ($c.name -eq 'W') { (PPath $c $rel) } else { (PPath $c $rel) } }
function FileHashOf($c, $rel) { PHash $c $rel }

# ------------------------------------------------------------------ X: Explorador -> árbol (Ctrl+V) y árbol -> Explorador (Ctrl+C + pegar real)
function Scen-Clip($c, $a) {
  $h = $a.h; $p = $a.p; $n = $c.name; $f1 = $c.f[0]
  Tab $h $c
  Write-Host "== $n`: portapapeles del sistema =="
  $srcA = Sha "$ExtDir\ext-a.txt"; $srcCarp = DirHash "$ExtDir\carp"
  # X1 Explorador (copiar) -> árbol (Ctrl+V): un archivo y una carpeta
  ExtClip @("$ExtDir\ext-a.txt", "$ExtDir\carp") 1
  Row $h $c $f1; $m = Mark; Key 'ctrl+v' 700
  Check "$n X1a Explorador -> árbol: Ctrl+V pega el archivo (hash igual)" ((PWait $c 'ext-a.txt' $true 12) -and ((PHash $c 'ext-a.txt') -eq $srcA)) (Since $m)
  $okDir = PWait $c 'carp/sub/dos.txt' $true 12
  $dh = if ($n -eq 'W') { DirHash (PPath $c 'carp') } else { WDirHash (PPath $c 'carp') }
  Check "$n X1b Explorador -> árbol: la carpeta llega con todo su contenido (hash igual)" ($okDir -and ($dh -eq $srcCarp)) "$dh <> $srcCarp"
  Check "$n X1c el origen no se tocó (copiar)" ((Test-Path "$ExtDir\ext-a.txt") -and (Test-Path "$ExtDir\carp\uno.txt"))
  Shot $p "$n-X1-explorador-a-arbol"
  # X2 Explorador (CORTAR, efecto 2) -> árbol: copia y borra el origen tras verificar
  [IO.File]::WriteAllText("$ExtDir\ext cut.txt", "para cortar desde fuera`n")
  ExtClip @("$ExtDir\ext cut.txt") 2
  $m = Mark; Row $h $c $f1; Key 'ctrl+v' 700
  Check "$n X2a cortar fuera + Ctrl+V: llega con el contenido" ((PWait $c 'ext cut.txt' $true 12) -and ((PRead $c 'ext cut.txt') -eq 'para cortar desde fuera')) (Since $m)
  Check "$n X2b el origen externo se borra solo tras copiar bien" (Wait-Path "$ExtDir\ext cut.txt" $false 10)
  # X3 árbol -> Explorador: Ctrl+C en el árbol y pegar REAL en el Explorador
  $out = "$ExtDir\out-$n"; New-Item -ItemType Directory $out -Force | Out-Null
  $dirName = 'carp'
  Row $h $c $f1; Key 'ctrl+c' 500
  $clip = ReadClip
  Check "$n X3a Ctrl+C publica CF_HDROP con efecto copiar (1)" (($clip -match 'EFFECT=1') -and ($clip -match 'PATH=.+')) $clip
  if ($n -eq 'L') { Check "$n X3b ruta WSL publicada como \\wsl.localhost\<distro>\…" ($clip -match [regex]::Escape('\\wsl.localhost\Ubuntu\tmp\dev48\proj\la.txt')) $clip }
  ExplorerPaste $out
  Check "$n X3c pegar en el Explorador deja una copia idéntica" ((Wait-Path "$out\$f1" $true 12) -and ((Sha "$out\$f1") -eq (PHash $c $f1))) (Get-ChildItem $out | Out-String)
  Row $h $c 'carp'; Key 'ctrl+c' 500
  ExplorerPaste $out
  $okc = Wait-Path "$out\carp\sub\dos.txt" $true 12
  Check "$n X3d carpeta: Ctrl+C en el árbol y pegar en el Explorador (contenido idéntico)" ($okc -and ((DirHash "$out\carp") -eq $srcCarp))
  Row $h $c 'carp'   # colapsa si estaba expandida
  # X4 cortar en el árbol: efecto 2 y no borra nada hasta pegar
  Row $h $c 'ext-a.txt'; Key 'ctrl+x' 500
  $clip = ReadClip
  Check "$n X4a Ctrl+X publica efecto mover (2) y no borra nada" (($clip -match 'EFFECT=2') -and (PExists $c 'ext-a.txt')) $clip
  Shot $p "$n-X4-cortado"
  # X5 rechazo: UNC de otra distro / de red -> mensaje, nada se crea
  ExtClip @('\\otroservidor\recurso\x.txt') 1
  $m = Mark; Row $h $c $f1; Key 'ctrl+v' 700
  Check "$n X5a una ruta de red de otro servidor se rechaza con mensaje" (Wait-Log 'Ruta de red no admitida' 5 $m) (Since $m)
  ExtClip @('\\wsl.localhost\OtraDistro\home\x.txt') 1
  $m = Mark; Key 'ctrl+v' 700
  Check "$n X5b UNC de otra distro se rechaza con mensaje" (Wait-Log 'no es la de AGCIA|Ruta de red no admitida' 5 $m) (Since $m)
  Shot $p "$n-X5-rechazo"
  Key 'esc' 100
}

# ------------------------------------------------------------------ Y: arrastre OLE real desde fuera
function Scen-Drop($c, $a) {
  $h = $a.h; $p = $a.p; $n = $c.name
  Tab $h $c
  Write-Host "== $n`: soltar desde fuera (OLE real) =="
  $srcHash = Sha "$ExtDir\ext-drag.txt"; $srcDir = DirHash "$ExtDir\carp-drag"
  $r = Rect $h
  foreach ($case in @(@{ what = "$ExtDir\ext-drag.txt"; name = 'ext-drag.txt'; to = 'dir1'; rel = 'dir1/ext-drag.txt' }, @{ what = "$ExtDir\carp-drag"; name = 'carp-drag'; to = ''; rel = 'carp-drag/sub/d2.txt' })) {
    $dp = Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @('-STA', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $DragSrc, '-Paths', $case.what, '-X', 1400, '-Y', 200) -PassThru
    Start-Sleep -Milliseconds 2500
    $sx = 1400 + 110; $sy = 200 + 35
    if ($case.to) { $ty = RowAt $c $case.to } else { $ty = 420 }
    $m = Mark
    [void][In47]::SetCursorPos($sx, $sy); Start-Sleep -Milliseconds 300
    Down 'l'; Start-Sleep -Milliseconds 200
    $tx = $r.l + $TX; $tyy = $r.t + $ty
    foreach ($i in 1..12) { [void][In47]::SetCursorPos([int]($sx + ($tx - $sx) * $i / 12), [int]($sy + ($tyy - $sy) * $i / 12)); Start-Sleep -Milliseconds 70 }
    Start-Sleep -Milliseconds 400
    Shot $p "$n-Y-arrastrando-$($case.name)"
    Up 'l'; Start-Sleep -Milliseconds 1200
    Stop-Process -Id $dp.Id -Force -ErrorAction SilentlyContinue
    $okp = PWait $c $case.rel $true 12
    if ($case.name -eq 'ext-drag.txt') { Check "$n Y1 soltar un archivo del exterior sobre la carpeta dir1 lo copia ahí (hash igual)" ($okp -and ((PHash $c $case.rel) -eq $srcHash) -and (Test-Path "$ExtDir\ext-drag.txt")) (Since $m) }
    else {
      $dh = if ($n -eq 'W') { DirHash (PPath $c 'carp-drag') } else { WDirHash (PPath $c 'carp-drag') }
      Check "$n Y2 soltar una carpeta en el vacío la copia a la raíz (contenido idéntico, origen intacto)" ($okp -and ($dh -eq $srcDir) -and (Test-Path "$ExtDir\carp-drag\d1.txt")) "$dh <> $srcDir | $(Since $m)"
    }
    Shot $p "$n-Y-soltado-$($case.name)"
    Start-Sleep -Milliseconds 800
  }
}

# ------------------------------------------------------------------ Z: W <-> L por el portapapeles del sistema (hash igual)
function Scen-Cross2($a) {
  $h = $a.h; $p = $a.p
  Write-Host '== Z: entre pestañas W <-> L (portapapeles del sistema) =='
  PWrite $W 'zw.txt' 'de W a L'; PWrite $L 'zl.txt' 'de L a W'; Start-Sleep -Milliseconds 1500
  Tab $h $W; Row $h $W 'zw.txt'; Key 'ctrl+c' 400
  Tab $h $L; Row $h $L 'lzeta.txt'; Key 'ctrl+v' 800
  Check 'Z1 Windows -> WSL (hash igual, origen intacto)' ((PWait $L 'zw.txt' $true 12) -and ((PHash $L 'zw.txt') -eq (PHash $W 'zw.txt')) -and (PExists $W 'zw.txt'))
  Row $h $L 'zl.txt'; Key 'ctrl+c' 400
  Tab $h $W; Row $h $W 'zeta.txt'; Key 'ctrl+v' 800
  Check 'Z2 WSL -> Windows por el helper con /mnt/c (hash igual, origen intacto)' ((PWait $W 'zl.txt' $true 12) -and ((PHash $W 'zl.txt') -eq (PHash $L 'zl.txt')) -and (PExists $L 'zl.txt'))
  PWrite $L 'zl-cut.txt' 'cortar L a W'; Start-Sleep -Milliseconds 1500
  Tab $h $L; Row $h $L 'zl-cut.txt'; Key 'ctrl+x' 400
  Tab $h $W; Row $h $W 'zeta.txt'; Key 'ctrl+v' 900
  Check 'Z3 cortar WSL -> Windows: llega y el origen se borra solo tras copiar' ((PWait $W 'zl-cut.txt' $true 12) -and (PWait $L 'zl-cut.txt' $false 10) -and ((PRead $W 'zl-cut.txt') -eq 'cortar L a W'))
  Shot $p 'Z-cross'
}

function Scen-Sym($a) {
  $h = $a.h; $p = $a.p
  Write-Host '== S: cortar WSL -> Windows una carpeta con enlace simbolico (QA 48 D1) =='
  Wsl "rm -rf /tmp/dev48/proj/symd; mkdir -p /tmp/dev48/proj/symd && printf 'real\n' > /tmp/dev48/proj/symd/real.txt && ln -s real.txt /tmp/dev48/proj/symd/lnk" | Out-Null
  Start-Sleep -Milliseconds 1500
  Tab $h $L; Row $h $L 'symd'; Key 'ctrl+x' 500
  Tab $h $W; Row $h $W 'zeta.txt'; $m = Mark; Key 'ctrl+v' 1200
  Check 'S1 llega real.txt a Windows (contenido igual)' ((PWait $W 'symd/real.txt' $true 12) -and ((PRead $W 'symd/real.txt') -eq 'real'))
  Check 'S2 el enlace no se copia a Windows' (-not (Test-Path -LiteralPath (PPath $W 'symd\lnk')))
  Check 'S3 el origen WSL se conserva entero (carpeta, real.txt y el enlace)' ((Wsl "test -f /tmp/dev48/proj/symd/real.txt && test -L /tmp/dev48/proj/symd/lnk && echo y || echo n") -eq 'y')
  Check 'S4 el aviso lo dice (omitio 1 enlace; el origen se conserva)' (Wait-Log 'Se omiti.\s*1 enlace simb.lico.*el origen se conserva' 6 $m) (Since $m)
  Shot $p 'S-symlink-corte'
}

try {
  Prep
  Write-Helpers
  Prep-Ext
  $sel = if ($Only) { $Only -split ',' } else { @('X', 'Y', 'Z', 'S') }
  $a = Start-App @("$Root\ProyW", '/tmp/dev48/proj')
  Check 'la ventana tiene el foco de primer plano' ([FG]::GetForegroundWindow() -eq $a.h)
  Start-Sleep -Seconds 2
  Shot $a.p '00-arranque'
  if ($sel -contains 'X') { Scen-Clip $W $a; Scen-Clip $L $a }
  if ($sel -contains 'Y') { Scen-Drop $W $a; Scen-Drop $L $a }
  if ($sel -contains 'Z') { Scen-Cross2 $a }
  if ($sel -contains 'S') { Scen-Sym $a }
  Stop-App $a
} finally {
  if ($a) { Stop-App $a }
  Clean-Trash
  Write-Host "FALLOS: $fails"
}
exit $fails
