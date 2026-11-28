<#
 s83-hover.ps1 - Story 83 (cierre v1.5, FR-70 AC1/AC3/AC4): coste de mover el raton continuamente sobre un terminal con y sin Ctrl.
 UNICA entrada inyectada de la story (no hay gancho de hover): movimiento de raton real + Ctrl mantenido, con un guarda ESTRICTO antes de
 CADA movimiento: el primer plano Y la ventana bajo el puntero deben ser de la app propia (por PID/HWND); si no, se suelta Ctrl y se aborta.
 Sin clics, sin teclas salvo Ctrl. Estado/LOCALAPPDATA/socket propios (agm-d83-h), helper propio por AGM_HELPER_BIN (solo release test-hooks).
 Fases (n s cada una): reposo | barrido sin Ctrl | barrido con Ctrl. Se mide CPU del arbol de procesos de la app, renders/wakeups (AGM_STATS)
 y, si el binario lleva el parche temporal bench/s83-linkbench.patch, el fichero AGM_LINK_BENCH (detecciones, tiempos, lotes STAT en vuelo).
   .\s83-hover.ps1 -Exe %TEMP%\agm-d83-hooks\agcia.exe -Tag new [-Secs 30]
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Tag = 'x', [int]$Secs = 30, [switch]$Helper)
. "$PSScriptRoot\common.ps1"
. "$PSScriptRoot\focus.ps1"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class H83 {
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk; public ushort sc; public uint fl; public uint t; public IntPtr ex; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, IN[] i, int sz);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static void Ctrl(bool up) { var i = new IN[1]; i[0].type = 1; i[0].ki.sc = 0x1D; i[0].ki.fl = 8u | (up ? 2u : 0u); SendInput(1, i, Marshal.SizeOf(typeof(IN))); }
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
  public static uint PidUnderCursor() { POINT p; GetCursorPos(out p); IntPtr w = GetAncestor(WindowFromPoint(p), 2); uint pid; GetWindowThreadProcessId(w, out pid); return pid; }
}
'@
[void][H83]::SetProcessDPIAware()
$res = "$PSScriptRoot\results"
$Root = "$env:TEMP\agm-d83-hov"; $LOG = "$Root\local\agm\logs\agm.log"; $LB = "$Root\linkbench.txt"
$S = 'agm-d83-h'; $W = '/tmp/agm-d83/hov'
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
function NowMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
function LogTs([string]$l) { [long](($l -split '[\[\]]')[1]) }
function MyApps { @(Get-CimInstance Win32_Process -Filter "Name='agcia.exe'" | Where-Object { $_.ExecutablePath -like '*agm-d83*' }) }
function KillMine { MyApps | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }
function TreeCpu([int]$appPid) { $t = 0.0; foreach ($p in (Get-Tree @($appPid) @('agcia.exe'))) { $c = [W32]::CpuSeconds([uint32]$p.ProcessId); if ($c -gt 0) { $t += $c } }; $t }
function Stats([long]$from, [long]$to) {
  $ls = @(Get-Content $LOG -ErrorAction SilentlyContinue | Where-Object { $_ -match 'stats renders=(\d+) wakeups=(\d+)' } | Where-Object { $t = LogTs $_; $t -ge $from -and $t -le $to })
  if ($ls.Count -lt 2) { return [ordered]@{ lines = $ls.Count } }
  $a = [regex]::Match($ls[0], 'renders=(\d+) wakeups=(\d+)'); $b = [regex]::Match($ls[-1], 'renders=(\d+) wakeups=(\d+)')
  [ordered]@{ lines = $ls.Count; renders_delta = [int]$b.Groups[1].Value - [int]$a.Groups[1].Value; wakeups_delta = [int]$b.Groups[2].Value - [int]$a.Groups[2].Value }
}
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$idle0 = [H83]::IdleSec(); "usuario sin entrada: $([math]::Round($idle0)) s; carga CPU host: $((Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime) %"
KillMine
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'; $env:AGM_LINK_BENCH = $LB
Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
if ($Helper) { $env:AGM_HELPER_BIN = '/tmp/agm-d83/agm-helper' } else { Remove-Item Env:AGM_HELPER_BIN -ErrorAction SilentlyContinue }
# Pantalla de prueba: 36 lineas con rutas que existen y que no, relativas al cwd del panel, absolutas, con sufijos y URLs.
WslS @"
tmux -L $S kill-server 2>/dev/null; rm -rf $W; mkdir -p $W/src; cd $W
for i in `$(seq 1 20); do echo x > src/f`$i.rs; echo y > src/g`$i.rs; done
: > screen.txt
for i in `$(seq 1 36); do n=`$((i % 20 + 1)); m=`$((i % 7 + 30)); echo "  Read(src/f`$n.rs:12:5)  $W/src/g`$n.rs:3  nofile/x`$m.rs  ../src/zz`$i.rs  https://example.com/p/`$i?a=1  lorem ipsum" >> screen.txt; done
wc -l screen.txt
"@ | Out-Null
[IO.File]::WriteAllText("$Root\state\state.json", "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"hov`",`"cwd`":`"$W`",`"origin`":`"$W`",`"session`":`"h-0`",`"cmd`":`"bash`"}],`"active`":0,`"tree_hidden`":true}", (New-Object Text.UTF8Encoding $false))
$p = Start-Candidate $Exe @(); $app = $p.Id
$t = Get-Date; while (-not (Get-Process -Id $app).MainWindowHandle -and ((Get-Date) - $t).TotalSeconds -lt 20) { Start-Sleep -Milliseconds 250 }
$h = [FG]::ByPid([uint32]$app)[0]
$summary = [ordered]@{ tag = $Tag; exe = $Exe; secs_por_fase = $Secs; helper_propio = [bool]$Helper; usuario_sin_entrada_s = [math]::Round($idle0); fases = [ordered]@{} }
try {
  Start-Sleep 3; Set-AppForeground $h
  Start-Sleep 2
  WslS "tmux -L $S send-keys -t '=h-0:' 'clear; cat $W/screen.txt' Enter" | Out-Null
  Start-Sleep 3
  $rc = New-Object H83+RECT; [void][H83]::GetClientRect($h, [ref]$rc); $o = New-Object H83+POINT; [void][H83]::ClientToScreen($h, [ref]$o)
  $x0 = $o.X + 60; $x1 = $o.X + $rc.r - 60; $y0 = $o.Y + [int]($rc.b * 0.18); $y1 = $o.Y + $rc.b - 70
  $summary.cliente = "$($rc.r)x$($rc.b) px; barrido x $x0..$x1 y $y0..$y1"; $summary.cliente
  function Own { ([FG]::GetForegroundWindow() -eq $h) -and ([H83]::PidUnderCursor() -eq $app) }
  function Sweep([bool]$ctrl, [int]$secs) {
    $abort = $null; $moves = 0; $x = $x0; $y = $y0; $dx = 7; $dy = 14; $sw = [Diagnostics.Stopwatch]::StartNew()
    if ($ctrl) { if ([FG]::GetForegroundWindow() -ne $h) { return 'ABORTA: primer plano ajeno' }; [H83]::Ctrl($false); Start-Sleep -Milliseconds 100 }
    try {
      while ($sw.Elapsed.TotalSeconds -lt $secs) {
        if ([FG]::GetForegroundWindow() -ne $h) { $abort = 'primer plano ajeno'; break }
        [void][H83]::SetCursorPos($x, $y)
        if (-not (Own)) { if ($moves -gt 0) { $abort = 'ventana bajo el puntero ajena'; break } }
        $moves++; $x += $dx
        if ($x -ge $x1 -or $x -le $x0) { $dx = -$dx; $y += $dy; if ($y -ge $y1 -or $y -le $y0) { $dy = -$dy } }
        Start-Sleep -Milliseconds 12
      }
    } finally { if ($ctrl) { [H83]::Ctrl($true) } }
    "mov=$moves$(if ($abort) { ' ABORTA: ' + $abort })"
  }
  $phases = @(@{ n = 'reposo'; ctrl = $false; move = $false }, @{ n = 'barrido_sin_ctrl'; ctrl = $false; move = $true }, @{ n = 'barrido_con_ctrl'; ctrl = $true; move = $true })
  foreach ($ph in $phases) {
    $c0 = TreeCpu $app; $t0 = NowMs; $info = ''
    if ($ph.move) { $info = Sweep $ph.ctrl $Secs } else { Start-Sleep $Secs }
    $t1 = NowMs; $c1 = TreeCpu $app
    if ($ph.ctrl) { $summary.captura = "$res\s83-hover-$Tag.png"; Start-Sleep -Milliseconds 300 }
    $dur = ($t1 - $t0) / 1000.0
    $summary.fases[$ph.n] = [ordered]@{ seg = [math]::Round($dur, 1); cpu_s = [math]::Round($c1 - $c0, 2); cpu_pct_nucleo = [math]::Round(100 * ($c1 - $c0) / $dur, 2); info = $info; stats = (Stats ($t0 - 12000) ($t1 + 12000)) }
    "$($ph.n): $($summary.fases[$ph.n] | ConvertTo-Json -Compress)"
    if ($info -match 'ABORTA') { break }
  }
  Start-Sleep 2
  if (Test-Path $LB) { $summary.linkbench = (Get-Content $LB -Raw).Trim(); "linkbench: $($summary.linkbench)" } else { $summary.linkbench = 'sin parche temporal' }
} finally {
  [H83]::Ctrl($true)
  if ($h) { $r = New-Object H83+RECT; [void][H83]::GetWindowRect($h, [ref]$r); $w = $r.r - $r.l; $hh = $r.b - $r.t
    if ($w -gt 0) { $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc(); [void][H83]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save("$res\s83-hover-$Tag.png", [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose() } }
  KillMine; WslS "tmux -L $S kill-server 2>/dev/null; true" | Out-Null
}
[IO.File]::WriteAllText("$res\s83-hover-$Tag.json", ($summary | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
"-> $res\s83-hover-$Tag.json"
