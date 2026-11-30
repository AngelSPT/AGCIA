<#
 dev97-open.ps1 - Story 97 (cierre v1.6, FR-71): apertura de proyecto asincrona. SIN entrada inyectada (los pasos van por AGM_TEST_SCRIPT, solo con
 el binario test-hooks). Todo aislado: LOCALAPPDATA/AGM_STATE_DIR en %TEMP%\agm-d97-open, socket tmux agm-d97-o, carpetas /tmp/agm-d97-o/{a,b,c}.
   .\dev97-open.ps1 -Base ...\base\agcia.exe -Hooks ...\hooks\agcia.exe [-Reps 5] [-DelayMs 2000] [-Tag d97]
 Fase A (AC2): `--open` con 3 rutas: tiempo hasta ventana visible que responde (startup.ps1, n=Reps): v1.5 (resuelve con wsl.exe antes de la ventana)
   frente a v1.6 con el sondeo simulado lento (AGM_TEST_PROBE_DELAY_MS) y sin retardo.
 Fase B (AC1): con la app abierta, el paso `open:<ruta>` abre una carpeta WSL; se muestrea el ping de la UI (SendMessageTimeout WM_NULL, ~cada 4 ms) durante
   la apertura. Solo v1.6 (el paso `open` solo existe con test-hooks y no hay build hooks de v1.5): sondeo de DelayMs ms simulado en segundo plano, y sin retardo. Se anota maximo, p99 y n de pings > 16 ms.
#>
param([Parameter(Mandatory)][string]$Base, [Parameter(Mandatory)][string]$Hooks, [int]$Reps = 5, [int]$DelayMs = 2000, [string]$Tag = 'd97')
. "$PSScriptRoot\common.ps1"
$ErrorActionPreference = 'Continue'
$Root = "$env:TEMP\agm-d97-open"; $res = "$PSScriptRoot\results"; $SOCK = 'agm-d97-o'
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class P97 {
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  public static double PingMs(IntPtr h) { var sw = System.Diagnostics.Stopwatch.StartNew(); IntPtr r; SendMessageTimeout(h, 0, IntPtr.Zero, IntPtr.Zero, 0, 10000, out r); return sw.Elapsed.TotalMilliseconds; }
}
'@
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
function Prep {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
  Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS, Env:AGM_TEST_PROBE_DELAY_MS -ErrorAction SilentlyContinue
  WslS "tmux -L $SOCK kill-server 2>/dev/null; mkdir -p /tmp/agm-d97-o/a /tmp/agm-d97-o/b /tmp/agm-d97-o/c" | Out-Null
}
function Pct([double[]]$a, [double]$p) { if (-not $a.Count) { return $null }; $s = $a | Sort-Object; $s[[math]::Min($s.Count - 1, [int][math]::Ceiling($p / 100 * $s.Count) - 1)] }
function Load { (1..3 | ForEach-Object { (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime; Start-Sleep 1 } | Measure-Object -Average).Average }
$out = [ordered]@{ tag = $Tag; delay_ms = $DelayMs; host_load_before = (Load) }
# ---- Fase A: --open x3, ventana
$args3 = @('--open', '/tmp/agm-d97-o/a', '--open', '/tmp/agm-d97-o/b', '--open', '/tmp/agm-d97-o/c', '--socket', $SOCK, '--ready-file', "$Root\ready.json")
$A = [ordered]@{}
foreach ($v in @(@{ n = 'v15'; exe = $Base; d = $null }, @{ n = 'v16_delay'; exe = $Hooks; d = $DelayMs }, @{ n = 'v16_sin_retardo'; exe = $Hooks; d = $null })) {
  Prep
  if ($v.d) { $env:AGM_TEST_PROBE_DELAY_MS = "$($v.d)" }
  "== fase A $($v.n)"
  $o = & "$PSScriptRoot\startup.ps1" -Exe $v.exe -ArgList $args3 -ReadyFile "$Root\ready.json" -Candidate agm -Route none -Variant "$Tag-open3-$($v.n)" -Reps $Reps -ColdIdleSeconds 3 -OutDir $res -Notes "story 97 FR-71 AC2: --open x3; $($v.n)" 2>&1 | Out-String -Stream | Select-Object -Last 6
  $o
  $f = "$res\agm-none-startup-$Tag-open3-$($v.n).json"
  if (Test-Path $f) { $j = Get-Content $f -Raw | ConvertFrom-Json; $A[$v.n] = [ordered]@{ window_p50 = $j.p50; samples = $j.samples } }
  Remove-Item Env:AGM_TEST_PROBE_DELAY_MS -ErrorAction SilentlyContinue
  WslS "tmux -L $SOCK kill-server 2>/dev/null; true" | Out-Null
}
$out.faseA = $A
# ---- Fase B: ping de UI durante un `open`
$B = [ordered]@{}
foreach ($v in @(@{ n = 'v16_delay'; exe = $Hooks; d = $DelayMs }, @{ n = 'v16_sin_retardo'; exe = $Hooks; d = $null })) {
  $rows = @()
  foreach ($rep in 1..3) {
    Prep
    [IO.File]::WriteAllText("$Root\state\state.json", "{`"version`":3,`"socket`":`"$SOCK`",`"tabs`":[],`"active`":0}", (New-Object Text.UTF8Encoding $false))
    if ($v.d) { $env:AGM_TEST_PROBE_DELAY_MS = "$($v.d)" }
    $env:AGM_TEST_SCRIPT = "open:/tmp/agm-d97-o/a"; $env:AGM_TEST_STEP_MS = '2500'
    $p = Start-Candidate $v.exe @('--socket', $SOCK)
    $t = Get-Date; while ($p.MainWindowHandle -eq [IntPtr]::Zero -and ((Get-Date) - $t).TotalSeconds -lt 20) { Start-Sleep -Milliseconds 100; $p.Refresh() }
    $h = $p.MainWindowHandle
    $sw = [Diagnostics.Stopwatch]::StartNew(); $pings = New-Object System.Collections.Generic.List[double]; $ts = New-Object System.Collections.Generic.List[double]
    while ($sw.Elapsed.TotalSeconds -lt 9) { $pings.Add([P97]::PingMs($h)); $ts.Add($sw.Elapsed.TotalSeconds); Start-Sleep -Milliseconds 4 }
    $win = $pings.ToArray()
    # ventana del paso `open` = de 2,5 s a 2,5 s + DelayMs + 2 s tras el primer ping (la app ya esta abierta al medir)
    $rows += [pscustomobject]@{ n = $win.Count; max_ms = [math]::Round(($win | Measure-Object -Maximum).Maximum, 1); p99_ms = [math]::Round((Pct $win 99), 1); over16 = @($win | Where-Object { $_ -gt 16 }).Count
      over16_t = ((0..($win.Count - 1) | Where-Object { $win[$_] -gt 16 } | ForEach-Object { '{0:N1}s={1:N0}ms' -f $ts[$_], $win[$_] }) -join ' ') }
    "[$($v.n)] rep ${rep}: pings=$($rows[-1].n) max=$($rows[-1].max_ms) ms p99=$($rows[-1].p99_ms) ms >16ms=$($rows[-1].over16) $($rows[-1].over16_t)"
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    Remove-Item Env:AGM_TEST_PROBE_DELAY_MS, Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    WslS "tmux -L $SOCK kill-server 2>/dev/null; true" | Out-Null
    Start-Sleep 2
  }
  $B[$v.n] = $rows
}
$out.faseB = $B
$out.host_load_after = (Load)
New-Item -ItemType Directory -Force $res | Out-Null
[IO.File]::WriteAllText("$res\dev97-open-$Tag.json", ($out | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
WslS "tmux -L $SOCK kill-server 2>/dev/null; rm -rf /tmp/agm-d97-o; true" | Out-Null
"-> $res\dev97-open-$Tag.json"
