<#
 dev97-v13.ps1 - Story 97 (cierre v1.6; copia de s75-v13.ps1: modos bars/img/r39 con sockets agm-d97-*): mediciones propias de v1.3 SIN entrada inyectada (ni teclas ni ratón: los pasos
 de la app van por AGM_TEST_SCRIPT, que solo existe con --features test-hooks; los binarios sin ganchos solo se observan).
 Todo aislado: LOCALAPPDATA/AGM_STATE_DIR en %TEMP%\agm-d97-v13, sockets tmux agm-d97-{b,g,r}, archivos en
 C:\Users\angel\dev\agm-d97-files y /tmp/agm-d97*. Con -Helper usa el helper AISLADO /tmp/agm-d97/helper-wrap.sh (solo lo honra
 un binario con test-hooks; antepone /tmp/agm-d97/bin al PATH del helper, donde un `tmux` envoltorio anota cada invocación en
 /tmp/agm-d97/tmux-calls.log y llama a /usr/bin/tmux).
   .\dev97-v13.ps1 -What bars -Exe ...\agcia.exe -Tag new [-Helper] [-Minutes 5] [-BurstSec 60]
        reposo de 5 min con 6 terminales con historial (barra), árbol con barra y editor con barra (largo.txt); renders/wakeups
        de AGM_STATS, CPU (idle.ps1) y, con -Helper, consultas de tmux en reposo; después R37: salida continua en las 6 terminales
        durante -BurstSec s (consultas/s, CPU de la app, del helper y del servidor tmux) y 60 s de calma posterior.
   .\dev97-v13.ps1 -What img -Exe ...hooks\agcia.exe -Img big100.png -Cycles 50 -StepMs 5000 [-Wsl] [-Helper]
        abrir/cerrar la imagen N veces (treeopen/eclose); RAM privada, Private WS del árbol y memoria GPU (contadores
        «GPU Process Memory») muestreadas; tiempo de carga (log) y bloqueo de la UI (SendMessageTimeout WM_NULL).
   .\dev97-v13.ps1 -What r39 -Exe ...hooks\agcia.exe -Helper [-Reps 5]
        R39: latencia del refresco de git/árbol tras crear un archivo, con y sin una carga de noise50.png (50 MB) por el helper.
#>
param([Parameter(Mandatory)][ValidateSet('bars', 'img', 'r39')][string]$What, [Parameter(Mandatory)][string]$Exe, [string]$Tag = 'x',
  [switch]$Helper, [int]$Minutes = 5, [int]$BurstSec = 60, [string]$Img = 'big100.png', [int]$Cycles = 50, [int]$StepMs = 5000,
  [switch]$Wsl, [int]$Reps = 5)
. "$PSScriptRoot\common.ps1"
$res = "$PSScriptRoot\results"
$Root = "$env:TEMP\agm-d97-v13"
$LOG = "$Root\local\agm\logs\agm.log"
$WinFiles = 'C:\Users\angel\dev\agm-d97-files'
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
function NowMs { [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() }
function LogTs([string]$l) { [long](($l -split '[\[\]]')[1]) }
function Prep {
  Get-CimInstance Win32_Process -Filter "Name='agcia.exe'" | Where-Object { $_.ExecutablePath -like '*agm-d97*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
  if ($Helper) { $env:AGM_HELPER_BIN = '/tmp/agm-d97/helper-wrap.sh' } else { Remove-Item Env:AGM_HELPER_BIN -ErrorAction SilentlyContinue }
  Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
}
function WriteState([string]$json) { [IO.File]::WriteAllText("$Root\state\state.json", $json, (New-Object Text.UTF8Encoding $false)) }
function MyApps { @(Get-CimInstance Win32_Process -Filter "Name='agcia.exe'" | Where-Object { $_.ExecutablePath -like '*agm-d97*' }) }
function KillMine { MyApps | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue } }
function Stats([long]$from, [long]$to) {
  $ls = @(Get-Content $LOG -ErrorAction SilentlyContinue | Where-Object { $_ -match 'stats renders=(\d+) wakeups=(\d+)' } | Where-Object { $t = LogTs $_; $t -ge $from -and $t -le $to })
  if ($ls.Count -lt 2) { return [ordered]@{ lines = $ls.Count } }
  $a = [regex]::Match($ls[0], 'renders=(\d+) wakeups=(\d+)'); $b = [regex]::Match($ls[-1], 'renders=(\d+) wakeups=(\d+)')
  [ordered]@{ lines = $ls.Count; secs = [math]::Round(((LogTs $ls[-1]) - (LogTs $ls[0])) / 1000.0, 1); renders_delta = [int]$b.Groups[1].Value - [int]$a.Groups[1].Value
    wakeups_delta = [int]$b.Groups[2].Value - [int]$a.Groups[2].Value; first = ($ls[0] -split '\] ')[1]; last = ($ls[-1] -split '\] ')[1] }
}
function TmuxCalls([long]$from, [long]$to) {
  $raw = WslS "cat /tmp/agm-d97/tmux-calls.log 2>/dev/null"
  $all = @(($raw -split "`n") | Where-Object { $_ } | Where-Object { $t = [double](($_ -split ' ')[0]) * 1000; $t -ge $from -and $t -le $to })
  [ordered]@{ total = $all.Count; scroll_queries = @($all | Where-Object { $_ -match 'display-message' -and $_ -match 'scroll_position' }).Count; other = @($all | Where-Object { -not ($_ -match 'scroll_position') } | ForEach-Object { (($_ -split ' ', 2)[1]) -replace '\s+', ' ' } | Select-Object -First 5) }
}
function TreeCpu([int]$appPid) { $t = 0.0; foreach ($p in (Get-Tree @($appPid) @('agcia.exe'))) { $c = [W32]::CpuSeconds([uint32]$p.ProcessId); if ($c -gt 0) { $t += $c } }; $t }
function WslCpu { # ticks (utime+stime) del helper aislado y del servidor tmux de agm-d97-b
  $o = WslS @'
h=0; for p in $(pgrep -f '^/tmp/agm-d97/agm-helper --stdio'); do set -- $(cut -d' ' -f14,15 /proc/$p/stat); h=$((h+$1+$2)); done
t=0; for p in $(pgrep -f 'tmux -L agm-d97-b'); do set -- $(cut -d' ' -f14,15 /proc/$p/stat); t=$((t+$1+$2)); done
echo "$h $t $(getconf CLK_TCK)"
'@
  $v = ($o.Trim() -split ' '); [ordered]@{ helper_ticks = [long]$v[0]; tmux_ticks = [long]$v[1]; hz = [long]$v[2] }
}
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class P97 {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  public static double PingMs(IntPtr h) { var sw = System.Diagnostics.Stopwatch.StartNew(); IntPtr r; SendMessageTimeout(h, 0, IntPtr.Zero, IntPtr.Zero, 0, 10000, out r); return sw.Elapsed.TotalMilliseconds; }
}
'@
function MainWin([int]$appPid) { (Get-Process -Id $appPid -ErrorAction SilentlyContinue).MainWindowHandle }
function PShot([int]$appPid, [string]$out) { # PrintWindow: no necesita primer plano ni entrada
  $h = MainWin $appPid; if (-not $h -or $h -eq [IntPtr]::Zero) { return "sin ventana" }
  $r = New-Object P97+RECT; [void][P97]::GetWindowRect($h, [ref]$r); $w = $r.r - $r.l; $hh = $r.b - $r.t
  $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [void][P97]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$out ${w}x$hh" }
function GpuMem([int]$appPid) {
  try { $s = (Get-Counter "\GPU Process Memory(pid_$($appPid)_*)\Shared Usage" -ErrorAction Stop).CounterSamples | Measure-Object CookedValue -Sum
    $d = (Get-Counter "\GPU Process Memory(pid_$($appPid)_*)\Dedicated Usage" -ErrorAction Stop).CounterSamples | Measure-Object CookedValue -Sum
    @([math]::Round($s.Sum / 1MB, 1), [math]::Round($d.Sum / 1MB, 1)) } catch { @(-1, -1) } }
function Launch([string[]]$a) { $p = Start-Candidate $Exe $a; $t = Get-Date; while (-not (MainWin $p.Id) -and ((Get-Date) - $t).TotalSeconds -lt 20) { Start-Sleep -Milliseconds 250 }; $p }
function Save($name, $obj) { $f = "$res\$name"; [IO.File]::WriteAllText($f, ($obj | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false)); "-> $f" }

switch ($What) {
  'bars' {
    Prep
    $S = 'agm-d97-b'
    WslS @"
tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; mkdir -p /tmp/$S/p1/src; cd /tmp/$S/p1
for i in `$(seq 1 120); do echo x > src/f`$i.txt; done; for i in `$(seq 1 80); do echo y > g`$i.txt; done
seq 1 4000 | sed 's/^/linea larga del editor numero /' > largo.txt
: > /tmp/agm-d97/tmux-calls.log
"@ | Out-Null
    $leaf = { param($i) "{`"t`":`"leaf`",`"id`":$i}" }
    $col = { param($a, $b, $c) "{`"t`":`"split`",`"axis`":`"v`",`"ratio`":333333,`"a`":$(& $leaf $a),`"b`":{`"t`":`"split`",`"axis`":`"v`",`"ratio`":500000,`"a`":$(& $leaf $b),`"b`":$(& $leaf $c)}}" }
    $panes = (0..5 | ForEach-Object { "{`"id`":$_,`"session`":`"b1-$_`",`"kind`":`"bash`"}" }) -join ','
    $layout = "{`"root`":{`"t`":`"split`",`"axis`":`"h`",`"ratio`":500000,`"a`":$(& $col 0 1 2),`"b`":$(& $col 3 4 5)},`"focus`":0,`"next`":6,`"panes`":[$panes]}"
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"p1`",`"cwd`":`"/tmp/$S/p1`",`"origin`":`"/tmp/$S/p1`",`"session`":`"b1-0`",`"cmd`":`"bash`",`"layout`":$layout,`"file`":`"/tmp/$S/p1/largo.txt`"}],`"active`":0,`"tree_hidden`":false,`"window`":{`"x`":80,`"y`":60,`"w`":1500,`"h`":950,`"maximized`":false,`"phys`":false}}"
    # historial en las 6 terminales a los 22 s del arranque (send-keys a MIS sesiones del socket agm-d97-b; nada se inyecta en Windows)
    $job = Start-Job -ScriptBlock { param($S) Start-Sleep 22; "for s in 0 1 2 3 4 5; do tmux -L $S send-keys -t `"=b1-`$s:`" 'clear; seq 1 3000' Enter; done`n#" | & wsl.exe -d Ubuntu -- bash -s } -ArgumentList $S
    $t0 = NowMs; $settle = 60
    & "$PSScriptRoot\idle.ps1" -Exe $Exe -Candidate agm -Route none -Variant "s75bars-$Tag" -Minutes $Minutes -SettleSeconds $settle -KeepRunning -OutDir $res -Notes "story 97: 6 terminales con historial (barra), arbol con barra y editor con barra (largo.txt 4000 lineas), $Minutes min; helper aislado=$Helper"
    $t1 = NowMs; Receive-Job $job -Wait -AutoRemoveJob | Out-Null
    $app = (MyApps | Select-Object -First 1).ProcessId
    $from = $t0 + $settle * 1000
    $sum = [ordered]@{ tag = $Tag; exe = $Exe; helper_aislado = [bool]$Helper; minutes = $Minutes; idle_stats = (Stats $from $t1) }
    if ($Helper) { $sum.idle_tmux = TmuxCalls $from $t1 }
    "reposo: $($sum.idle_stats | ConvertTo-Json -Compress)"; if ($Helper) { "tmux en reposo: $($sum.idle_tmux | ConvertTo-Json -Compress)" }
    PShot $app "$res\dev97-bars-$Tag.png"
    if ($BurstSec -gt 0 -and $app) {
      $n = $BurstSec * 10
      $c0 = TreeCpu $app; $w0 = WslCpu; $t2 = NowMs
      WslS "for s in 0 1 2 3 4 5; do tmux -L $S send-keys -t `"=b1-`$s:`" 'for i in `$(seq 1 $n); do date +%T.%N; sleep 0.1; done' Enter; done" | Out-Null
      Start-Sleep -Seconds ($BurstSec + 2)
      $t3 = NowMs; $c1 = TreeCpu $app; $w1 = WslCpu
      $dur = ($t3 - $t2) / 1000.0
      $sum.burst = [ordered]@{ secs = [math]::Round($dur, 1); app_tree_pct_core = [math]::Round(100 * ($c1 - $c0) / $dur, 2)
        helper_pct_core = [math]::Round(100 * ($w1.helper_ticks - $w0.helper_ticks) / $w0.hz / $dur, 2); tmux_server_pct_core = [math]::Round(100 * ($w1.tmux_ticks - $w0.tmux_ticks) / $w0.hz / $dur, 2)
        stats = (Stats $t2 $t3) }
      if ($Helper) { $q = TmuxCalls $t2 $t3; $sum.burst.tmux = $q; $sum.burst.scroll_queries_per_s = [math]::Round($q.scroll_queries / $dur, 2) }
      "rafaga: $($sum.burst | ConvertTo-Json -Compress -Depth 4)"
      Start-Sleep -Seconds 63; $t4 = NowMs
      $sum.after = [ordered]@{ stats = (Stats ($t3 + 3000) $t4) }; if ($Helper) { $sum.after.tmux = TmuxCalls ($t3 + 3000) $t4 }
      "calma: $($sum.after | ConvertTo-Json -Compress -Depth 4)"
    }
    KillMine; WslS "tmux -L $S kill-server 2>/dev/null; true" | Out-Null
    Save "dev97-bars-$Tag.json" $sum
  }
  'img' {
    Prep
    $S = 'agm-d97-g'
    if ($Wsl) { $dirW = '/tmp/agm-d97/files'; $cwd = $dirW; $origin = $dirW } else { $cwd = '/mnt/c/Users/angel/dev/agm-d97-files'; $origin = $WinFiles }
    WslS "tmux -L $S kill-server 2>/dev/null; true" | Out-Null
    $originJ = $origin.Replace('\', '\\')
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"img`",`"cwd`":`"$cwd`",`"origin`":`"$originJ`",`"session`":`"g-0`",`"cmd`":`"bash`"}],`"active`":0,`"tree_hidden`":false,`"window`":{`"x`":80,`"y`":60,`"w`":1400,`"h`":900,`"maximized`":false,`"phys`":false}}"
    $steps = @('nop', 'nop', 'nop') + (1..$Cycles | ForEach-Object { "treeopen:$Img"; 'eclose' }) + @('nop', 'nop', 'nop', 'nop')
    $env:AGM_TEST_SCRIPT = $steps -join ','; $env:AGM_TEST_STEP_MS = "$StepMs"
    $p = Launch @(); $h = MainWin $p.Id
    $shot = $null; $samples = @(); $tEnd = (Get-Date).AddMilliseconds($StepMs * ($steps.Count + 2) + 15000); $maxPing = 0.0
    while ((Get-Date) -lt $tEnd -and -not $p.HasExited) {
      $ping = [P97]::PingMs($h); if ($ping -gt $maxPing) { $maxPing = $ping }
      $p.Refresh(); $g = GpuMem $p.Id; $m = Get-Mem (Get-Tree @($p.Id) @('agcia.exe'))
      if (-not $shot -and (Get-Content $LOG -ErrorAction SilentlyContinue | Select-String -SimpleMatch ' lista en ')) { $shot = PShot $p.Id "$res\dev97-img-$Tag.png" }
      $samples += [pscustomobject]@{ t = NowMs; priv_mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1); tree_pws_mb = [math]::Round($m.pws_mb, 1); gpu_shared_mb = $g[0]; gpu_dedicated_mb = $g[1]; ping_ms = [math]::Round($ping, 1) }
      if ((Get-Content $LOG -ErrorAction SilentlyContinue | Select-String -SimpleMatch 'script: nop' | Measure-Object).Count -ge 7) { Start-Sleep 3; break }
    }
    $log = @(Get-Content $LOG)
    $opens = @($log | Where-Object { $_ -match "script: treeopen" } | ForEach-Object { LogTs $_ })
    $closes = @($log | Where-Object { $_ -match "script: eclose" } | ForEach-Object { LogTs $_ })
    $ready = @($log | Where-Object { $_ -match 'visor: imagen .* lista en (\d+) ms' } | ForEach-Object { [int]([regex]::Match($_, 'lista en (\d+) ms').Groups[1].Value) })
    $fail = @($log | Where-Object { $_ -match 'no se muestra como imagen' } | Select-Object -First 2)
    $base = @($samples | Where-Object { $opens.Count -and $_.t -lt $opens[0] } | Select-Object -Last 3)
    function Med($xs) { $a = @($xs | Sort-Object); if ($a.Count) { $a[[int][math]::Floor(($a.Count - 1) / 2)] } else { $null } }
    $cyc = @()
    for ($i = 0; $i -lt $opens.Count; $i++) {
      $o = @($samples | Where-Object { $_.t -ge $opens[$i] -and ($i -ge $closes.Count -or $_.t -lt $closes[$i]) })
      $nextOpen = if ($i + 1 -lt $opens.Count) { $opens[$i + 1] } else { [long]::MaxValue }
      $c = @($samples | Where-Object { $i -lt $closes.Count -and $_.t -ge $closes[$i] -and $_.t -lt $nextOpen } | Select-Object -Last 1)
      $cyc += [pscustomobject]@{ n = $i + 1; open_priv_max = ($o | Measure-Object priv_mb -Maximum).Maximum; open_gpu_max = ($o | Measure-Object gpu_shared_mb -Maximum).Maximum
        closed_priv = $c.priv_mb; closed_tree_pws = $c.tree_pws_mb; closed_gpu = $c.gpu_shared_mb; open_ping_max = ($o | Measure-Object ping_ms -Maximum).Maximum }
    }
    $sum = [ordered]@{ tag = $Tag; img = $Img; wsl = [bool]$Wsl; cycles = $Cycles; step_ms = $StepMs; loads_ms = $ready; load_ms_p50 = (Med $ready); load_ms_max = ($ready | Measure-Object -Maximum).Maximum
      errors = $fail; max_ui_ping_ms = [math]::Round($maxPing, 1)
      baseline = [ordered]@{ priv_mb = (Med ($base | ForEach-Object priv_mb)); tree_pws_mb = (Med ($base | ForEach-Object tree_pws_mb)); gpu_shared_mb = (Med ($base | ForEach-Object gpu_shared_mb)) }
      cycles_detail = $cyc; samples = $samples }
    if ($cyc.Count) {
      $first = $cyc[0]; $last = $cyc[-1]
      $sum.closed_growth_first_to_last = [ordered]@{ priv_mb = [math]::Round($last.closed_priv - $first.closed_priv, 1); tree_pws_mb = [math]::Round($last.closed_tree_pws - $first.closed_tree_pws, 1); gpu_shared_mb = [math]::Round($last.closed_gpu - $first.closed_gpu, 1) }
      $sum.closed_vs_baseline_last = [ordered]@{ priv_mb = [math]::Round($last.closed_priv - $sum.baseline.priv_mb, 1); tree_pws_mb = [math]::Round($last.closed_tree_pws - $sum.baseline.tree_pws_mb, 1); gpu_shared_mb = [math]::Round($last.closed_gpu - $sum.baseline.gpu_shared_mb, 1) }
      $sum.open_peak = [ordered]@{ priv_mb = ($cyc | Measure-Object open_priv_max -Maximum).Maximum; gpu_shared_mb = ($cyc | Measure-Object open_gpu_max -Maximum).Maximum }
    }
    "imagen $Img x$($opens.Count): base priv=$($sum.baseline.priv_mb) gpu=$($sum.baseline.gpu_shared_mb) | carga p50=$($sum.load_ms_p50) max=$($sum.load_ms_max) ms | ping UI max=$($sum.max_ui_ping_ms) ms | errores=$($fail.Count)"
    if ($cyc.Count) { "cerrada (1.er ciclo) priv=$($cyc[0].closed_priv) gpu=$($cyc[0].closed_gpu) | (ultimo) priv=$($cyc[-1].closed_priv) gpu=$($cyc[-1].closed_gpu) | pico abierta priv=$($sum.open_peak.priv_mb) gpu=$($sum.open_peak.gpu_shared_mb)" }
    KillMine; WslS "tmux -L $S kill-server 2>/dev/null; true" | Out-Null
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    Save "dev97-img-$Tag.json" $sum
  }
  'r39' {
    Prep
    $S = 'agm-d97-r'
    WslS @"
tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; mkdir -p /tmp/$S/repo/src; cd /tmp/$S/repo
for i in `$(seq 1 300); do echo x > src/f`$i.rs; done; cp /tmp/agm-d97/files/noise50.png .
git init -q && git add -A && git -c user.email=t@t -c user.name=t commit -qm init && echo ok
"@ | Out-Null
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"repo`",`"cwd`":`"/tmp/$S/repo`",`"origin`":`"/tmp/$S/repo`",`"session`":`"r-0`",`"cmd`":`"bash`"}],`"active`":0,`"tree_hidden`":false}"
    $steps = @('nop', 'nop') + (1..$Reps | ForEach-Object { 'treeopen:noise50.png'; 'eclose' }) + @('nop')
    $env:AGM_TEST_SCRIPT = $steps -join ','; $env:AGM_TEST_STEP_MS = '9000'
    $p = Launch @(); $h = MainWin $p.Id
    function LastGit { Get-Content $LOG -ErrorAction SilentlyContinue | Where-Object { $_ -match '\] git: ' } | Select-Object -Last 1 }
    function Change([int]$k, [string]$kind) {
      $before = LastGit; $maxPing = 0.0
      $t0 = [long](WslS "cd /tmp/$S/repo && date +%s%3N && echo $k > nuevo-$kind-$k.txt" | Select-Object -First 1)
      $dl = (Get-Date).AddSeconds(10); do { $pg = [P97]::PingMs($h); if ($pg -gt $maxPing) { $maxPing = $pg }; Start-Sleep -Milliseconds 20; $now = LastGit } while ($now -eq $before -and (Get-Date) -lt $dl)
      if ($now -eq $before) { [pscustomobject]@{ kind = $kind; k = $k; git_ms = $null; ui_ping_max_ms = [math]::Round($maxPing, 1) } } else { [pscustomobject]@{ kind = $kind; k = $k; git_ms = (LogTs $now) - $t0; ui_ping_max_ms = [math]::Round($maxPing, 1) } }
    }
    $rows = @(); $seenO = 0; $seenC = 0; $tEnd = (Get-Date).AddSeconds(9 * ($steps.Count + 2))
    while ((Get-Date) -lt $tEnd -and $rows.Count -lt 2 * $Reps) {
      $lg = @(Get-Content $LOG -ErrorAction SilentlyContinue)
      $o = @($lg | Where-Object { $_ -match 'script: treeopen' }).Count; $c = @($lg | Where-Object { $_ -match 'script: eclose' }).Count
      if ($o -gt $seenO) { $seenO = $o; Start-Sleep -Milliseconds 60; $rows += Change $o 'con-carga' }
      elseif ($c -gt $seenC) { $seenC = $c; Start-Sleep -Seconds 3; $rows += Change $c 'sin-carga' }
      Start-Sleep -Milliseconds 40
    }
    $ready = @(Get-Content $LOG | Where-Object { $_ -match 'visor: imagen .* lista en (\d+) ms' } | ForEach-Object { [int]([regex]::Match($_, 'lista en (\d+) ms').Groups[1].Value) })
    $sum = [ordered]@{ tag = $Tag; image = 'noise50.png 4100x4100 (50,45 MB)'; loads_ms = $ready; rows = $rows
      git_ms_con_carga = @($rows | Where-Object { $_.kind -eq 'con-carga' } | ForEach-Object git_ms); git_ms_sin_carga = @($rows | Where-Object { $_.kind -eq 'sin-carga' } | ForEach-Object git_ms) }
    $rows | Format-Table | Out-String -Stream | Where-Object { $_ }
    "cargas: $($ready -join ', ') ms"
    KillMine; WslS "tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; true" | Out-Null
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    Save "dev97-r39-$Tag.json" $sum
  }
}
