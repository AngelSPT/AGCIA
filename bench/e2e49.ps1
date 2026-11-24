<#
 e2e49.ps1 - e2e del spike de la story 49 (arrastrar DESDE el arbol HACIA el Explorador) con raton y teclado REALES.
 Estado aislado (-Root), socket tmux propio dev49e, helper del worktree (/tmp/dev49/agm-helper). Explorador REAL como destino
 (una ventana de Explorador abierta en $Root\Dest, que se cierra al final).
   .\e2e49.ps1 -Exe <agcia.exe> -Root <dir> -Out <capturas>
 Escenarios por contexto (W = proyecto Windows, L = proyecto WSL): 1 soltar en el Explorador (copia, hash igual, origen intacto)
 2 Esc cancela (nada se copia) 3 salir y volver a la ventana (el arrastre INTERNO de la 47 sigue: mueve) 4 arrastre interno normal.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Out, [string]$Helper = '/tmp/dev49/agm-helper')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class In49 {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte sc, uint fl, UIntPtr ex);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool IsHungAppWindow(IntPtr h);
}
'@
[void][In49]::SetProcessDPIAware()
$Sock = 'dev49e'
$LogPath = "$Root\local\agm\logs\agm.log"
$fails = 0
function Ok($m) { Write-Host "ok:   $m" }
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }
function Check($n, $c, $d = '') { if ($c) { Ok $n } else { Fail "$n $d" } }
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
function LogText { if (-not (Test-Path $LogPath)) { return '' }; try { $fs = New-Object IO.FileStream($LogPath, 'Open', 'Read', 'ReadWrite,Delete'); $sr = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8); $t = $sr.ReadToEnd(); $sr.Close(); $t } catch { '' } }
function Rect($h) { $r = New-Object In49+R; [void][In49]::GetWindowRect($h, [ref]$r); $r }
function Down { [In49]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero) }
function Up { [In49]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
function Click($h, [int]$x, [int]$y, [int]$wait = 400) { $r = Rect $h; [void][In49]::SetCursorPos($r.l + $x, $r.t + $y); Start-Sleep -Milliseconds 200; Down; Start-Sleep -Milliseconds 60; Up; Start-Sleep -Milliseconds $wait }
function Shot($p, $n) { & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "$n.png") | Out-Null }
function Sha($p) { (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash }
function WSha($p) { (Wsl "sha256sum '$p' 2>/dev/null | cut -d' ' -f1").ToUpper() }
$ROW0 = 103; $ROWH = 24; $TX = 70
function RowY([int]$i) { $ROW0 + $ROWH * $i }
function Move-To([int]$x1, [int]$y1, [int]$x2, [int]$y2, [int]$steps = 12, [int]$ms = 70) { foreach ($i in 1..$steps) { [void][In49]::SetCursorPos([int]($x1 + ($x2 - $x1) * $i / $steps), [int]($y1 + ($y2 - $y1) * $i / $steps)); Start-Sleep -Milliseconds $ms } }

$Dest = "$Root\Dest"
function Prep {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory "$Root\state", "$Root\local", $Out, "$Root\ProyW\dir1", "$Root\ProyW\dir2", $Dest -Force | Out-Null
  [IO.File]::WriteAllText("$Root\ProyW\a.txt", "contenido A`n")
  [IO.File]::WriteAllText("$Root\ProyW\b.md", "contenido B`n")
  [IO.File]::WriteAllText("$Root\ProyW\zeta.txt", "zeta`n")
  New-Item -ItemType Directory "$Root\ProyW\carp\sub" -Force | Out-Null
  [IO.File]::WriteAllText("$Root\ProyW\carp\c1.txt", "c1`n"); [IO.File]::WriteAllText("$Root\ProyW\carp\sub\c2.txt", "c2`n")
  Wsl "rm -rf /tmp/dev49/proj; mkdir -p /tmp/dev49/proj/dir1 /tmp/dev49/proj/dir2 /tmp/dev49/proj/carp/sub; printf 'contenido LA\n' > /tmp/dev49/proj/la.txt; printf 'contenido LB\n' > /tmp/dev49/proj/lb.md; printf 'lz\n' > /tmp/dev49/proj/lzeta.txt; printf 'c1\n' > /tmp/dev49/proj/carp/c1.txt; printf 'c2\n' > /tmp/dev49/proj/carp/sub/c2.txt" | Out-Null
  [IO.File]::WriteAllText("$Root\state\config.toml", "cmd = `"bash`"`nsocket = `"$Sock`"")
  Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
}
function Start-App([string[]]$open) {
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = $Helper
  Remove-Item $LogPath -ErrorAction SilentlyContinue
  $a0 = @(); foreach ($o in $open) { $a0 += @('--open', $o) }
  $p = Start-Process -FilePath $Exe -ArgumentList $a0 -PassThru
  Remove-Item env:AGM_HELPER_BIN -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 9
  $h = Get-AppWindow $p; Set-AppForeground $h
  [void][In49]::SetWindowPos($h, [IntPtr]::Zero, 100, 60, 1216, 808, 4)
  Start-Sleep -Milliseconds 1200
  @{ p = $p; h = $h }
}
function Stop-App($a) { if ($a -and $a.p -and -not $a.p.HasExited) { Stop-Process -Id $a.p.Id -Force -ErrorAction SilentlyContinue }; Start-Sleep -Seconds 1; Wsl "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null }
# Ventana de Explorador REAL en $Dest, colocada en (1350,100) 520x520.
$Shell = New-Object -ComObject Shell.Application
function Open-Explorer {
  Start-Process explorer.exe -ArgumentList "`"$Dest`""
  $t0 = Get-Date
  while (((Get-Date) - $t0).TotalSeconds -lt 15) {
    foreach ($w in $Shell.Windows()) { try { if ($w.Document.Folder.Self.Path -eq $Dest) { $script:ExpWin = $w; $hh = [IntPtr]$w.HWND; [void][In49]::SetWindowPos($hh, [IntPtr]::Zero, 1350, 100, 520, 520, 4); Start-Sleep -Milliseconds 800; return $hh } } catch {} }
    Start-Sleep -Milliseconds 300
  }
  throw 'no se abrio el Explorador'
}
$W = @{ name = 'W'; tab = @(132, 52); root = "$Root\ProyW" }
$L = @{ name = 'L'; tab = @(255, 52); root = '/tmp/dev49/proj' }
function PPath($c, $rel) { if ($c.name -eq 'W') { Join-Path $c.root ($rel -replace '/', '\') } else { "$($c.root)/$rel" } }
function PExists($c, $rel) { if ($c.name -eq 'W') { Test-Path -LiteralPath (PPath $c $rel) } else { (Wsl "test -e '$(PPath $c $rel)' && echo y || echo n") -eq 'y' } }
function PWait($c, $rel, [bool]$e = $true, [int]$sec = 8) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt $sec) { if ((PExists $c $rel) -eq $e) { return $true }; Start-Sleep -Milliseconds 200 }; return $false }
function PHash($c, $rel) { if ($c.name -eq 'W') { Sha (PPath $c $rel) } else { WSha (PPath $c $rel) } }
function PList($c) { if ($c.name -eq 'W') { Get-ChildItem -LiteralPath $c.root -Force | ForEach-Object { @{ n = $_.Name; d = [bool]$_.PSIsContainer } } } else { (Wsl "find '$($c.root)' -mindepth 1 -maxdepth 1 -printf '%y %f\n'") -split "`n" | Where-Object { $_ } | ForEach-Object { @{ n = $_.Substring(2); d = ($_[0] -eq 'd') } } } }
function RowIdx($c, $name) {
  $it = @(PList $c | Where-Object { $_.n -notlike '.agm-tmp*' })
  $keys = @($it | ForEach-Object { $(if ($_.d) { '0' } else { '1' }) + $_.n.ToLowerInvariant() + '|' + $_.n })
  $sorted = [string[]]$keys; [Array]::Sort($sorted, [StringComparer]::Ordinal)
  for ($i = 0; $i -lt $sorted.Count; $i++) { if ($sorted[$i].EndsWith("|$name")) { return $i } }
  -1
}
function RowAt($c, $name) { RowY (RowIdx $c $name) }
function Tab($h, $c) { Click $h $c.tab[0] $c.tab[1] 900 }
function Clean-Dest { Get-ChildItem -LiteralPath $Dest -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 500 }
function Responsive($a, $n) {
  $a.p.Refresh()
  Check "$n la app sigue viva y sin colgarse" ((-not $a.p.HasExited) -and $a.p.Responding -and -not [In49]::IsHungAppWindow($a.h))
}
function Wait-Dest($rel, [int]$sec = 12) { $t0 = Get-Date; while (((Get-Date) - $t0).TotalSeconds -lt $sec) { if (Test-Path -LiteralPath (Join-Path $Dest $rel)) { Start-Sleep -Milliseconds 600; return $true }; Start-Sleep -Milliseconds 250 }; return $false }

# Arrastrar desde la fila $name del arbol hasta el Explorador; $mode = drop | esc | back (sale por la derecha y vuelve a $backRow).
function Drag-Out($a, $c, $name, $mode, $backRow = '') {
  $h = $a.h; $r = Rect $h
  $y = RowAt $c $name
  [void][In49]::SetCursorPos($r.l + $TX, $r.t + $y); Start-Sleep -Milliseconds 300
  Down; Start-Sleep -Milliseconds 150
  Move-To ($r.l + $TX) ($r.t + $y) ($r.l + $TX + 30) ($r.t + $y + 5) 4 40
  if ($mode -eq 'back') {
    Move-To ($r.l + $TX + 30) ($r.t + $y + 5) ($r.r + 80) ($r.t + $y + 5) 10 60
    Start-Sleep -Milliseconds 800
    $ty = RowAt $c $backRow
    Move-To ($r.r + 80) ($r.t + $y + 5) ($r.l + $TX) ($r.t + $ty) 14 60
    Start-Sleep -Milliseconds 500
    Up; Start-Sleep -Milliseconds 1200
    return
  }
  $ex = 1350 + 260; $ey = 100 + 300
  Move-To ($r.l + $TX + 30) ($r.t + $y + 5) $ex $ey 16 60
  Start-Sleep -Milliseconds 700
  Shot $a.p "$($c.name)-arrastrando-$name-$mode"
  if ($mode -eq 'esc') { [In49]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [In49]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500 }
  Up; Start-Sleep -Milliseconds 1500
}

function Scen($c, $a) {
  $h = $a.h; $n = $c.name
  Tab $h $c
  Write-Host "== $n`: arrastrar hacia fuera =="
  $fa = if ($n -eq 'W') { 'a.txt' } else { 'la.txt' }
  $fb = if ($n -eq 'W') { 'b.md' } else { 'lb.md' }
  $srcA = PHash $c $fa
  Clean-Dest
  Drag-Out $a $c $fa 'drop'
  $okf = Wait-Dest $fa
  Check "$n 1 soltar el archivo $fa en el Explorador lo copia (hash igual, origen intacto)" ($okf -and ((Sha "$Dest\$fa") -eq $srcA) -and (PExists $c $fa)) "dest: $((Get-ChildItem $Dest -Name) -join ',')"
  Shot $a.p "$n-soltado-$fa"; Responsive $a "$n 1"
  Drag-Out $a $c 'carp' 'drop'
  $okd = Wait-Dest 'carp\sub\c2.txt'
  Check "$n 1b soltar la carpeta carp en el Explorador la copia entera (origen intacto)" ($okd -and (Test-Path "$Dest\carp\c1.txt") -and (PExists $c 'carp/sub/c2.txt')) "dest: $((Get-ChildItem $Dest -Recurse -Name) -join ',')"
  Responsive $a "$n 1b"
  Clean-Dest
  Drag-Out $a $c $fb 'esc'
  Check "$n 2 Esc durante el arrastre no copia nada y el origen sigue" ((@(Get-ChildItem $Dest -Force).Count -eq 0) -and (PExists $c $fb))
  Responsive $a "$n 2"
  $hb = PHash $c $fb
  Drag-Out $a $c $fb 'back' 'dir1'
  Check "$n 3 salir de la ventana y volver sobre dir1: el arrastre interno de la 47 mueve $fb" ((PWait $c "dir1/$fb" $true 10) -and ((PHash $c "dir1/$fb") -eq $hb) -and (PWait $c $fb $false 5)) "dest: $((Get-ChildItem $Dest -Name) -join ',')"
  Check "$n 3b ... y no copio nada al Explorador" (@(Get-ChildItem $Dest -Force).Count -eq 0)
  Responsive $a "$n 3"
  $zn = if ($n -eq 'W') { 'zeta.txt' } else { 'lzeta.txt' }
  $zh = PHash $c $zn
  $r = Rect $h; $y = (RowAt $c $zn) + $ROWH; $ty = (RowAt $c 'dir2') + $ROWH  # dir1 quedo expandida en el paso 3 (+1 fila)
  [void][In49]::SetCursorPos($r.l + $TX, $r.t + $y); Start-Sleep -Milliseconds 250
  Down; Start-Sleep -Milliseconds 120
  Move-To ($r.l + $TX) ($r.t + $y) ($r.l + $TX) ($r.t + $ty) 8 60
  Start-Sleep -Milliseconds 250; Up; Start-Sleep -Milliseconds 1000
  Check "$n 4 el arrastre interno (sin salir) sigue moviendo $zn a dir2" ((PWait $c "dir2/$zn" $true 10) -and ((PHash $c "dir2/$zn") -eq $zh) -and (PWait $c $zn $false 5))
  Shot $a.p "$n-interno"
  Responsive $a "$n 4"
}

try {
  Prep
  $a = Start-App @("$Root\ProyW", '/tmp/dev49/proj')
  $exp = Open-Explorer
  Set-AppForeground $a.h
  Start-Sleep -Milliseconds 800
  Shot $a.p '00-arranque'
  Scen $W $a
  Scen $L $a
  $lg = LogText
  Check 'sin panics en el log' ($lg -notmatch 'panic')
  Stop-App $a
} finally {
  if ($a) { Stop-App $a }
  try { if ($script:ExpWin) { $script:ExpWin.Quit() } } catch {}
  Write-Host "FALLOS: $fails"
}
exit $fails
