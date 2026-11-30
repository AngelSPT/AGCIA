<#
 dev97-v14.ps1 - Story 97 (cierre v1.6; copia de s79-v14.ps1 con rutas agm-d97): mediciones propias de v1.4. SIN entrada inyectada: los pasos van por AGM_TEST_SCRIPT
 (solo con --features test-hooks; pasos nuevos selall/selclear/selclick/selstate/seldelete/seldrop/treedlg). Aislado: LOCALAPPDATA y
 AGM_STATE_DIR en %TEMP%\agm-d97-v13, sockets tmux agm-d97-*, archivos en /tmp/agm-d97/* (WSL). Con -Helper usa AGM_HELPER_BIN=/tmp/agm-d97/agm-helper
   .\dev97-v14.ps1 -What idle -Exe ...hooks\agcia.exe -Tag sel1000 [-NoSel]   # 6 terminales + arbol de 1500 filas con 1000 seleccionadas, 5 min
   .\dev97-v14.ps1 -What sel  -Exe ...hooks\agcia.exe -Rows 5000|50000        # Ctrl+A, Mayus+clic extremo a extremo, limpiar; tiempos y ping de UI
   .\dev97-v14.ps1 -What ops  -Exe ...hooks\agcia.exe -Helper                  # mover y borrar 2000 archivos (WSL), ping de UI y CPU
   .\dev97-v14.ps1 -What nfr5 -Exe ...hooks\agcia.exe [-NoSel]                 # NFR-5 (throughput) con el arbol con seleccion
#>
param([Parameter(Mandatory)][ValidateSet('idle', 'sel', 'ops', 'opswin', 'nfr5')][string]$What, [Parameter(Mandatory)][string]$Exe, [string]$Tag = 'x',
  [switch]$Helper, [int]$Minutes = 5, [int]$Rows = 5000, [int]$StepMs = 2500, [int]$Files = 2000, [switch]$NoSel)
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
public static class S79 {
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
  $r = New-Object S79+RECT; [void][S79]::GetWindowRect($h, [ref]$r); $w = $r.r - $r.l; $hh = $r.b - $r.t
  $bmp = New-Object System.Drawing.Bitmap $w, $hh; $g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
  [void][S79]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose(); $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose(); "$out ${w}x$hh" }
function GpuMem([int]$appPid) {
  try { $s = (Get-Counter "\GPU Process Memory(pid_$($appPid)_*)\Shared Usage" -ErrorAction Stop).CounterSamples | Measure-Object CookedValue -Sum
    $d = (Get-Counter "\GPU Process Memory(pid_$($appPid)_*)\Dedicated Usage" -ErrorAction Stop).CounterSamples | Measure-Object CookedValue -Sum
    @([math]::Round($s.Sum / 1MB, 1), [math]::Round($d.Sum / 1MB, 1)) } catch { @(-1, -1) } }
function Launch([string[]]$a) { $p = Start-Candidate $Exe $a; $t = Get-Date; while (-not (MainWin $p.Id) -and ((Get-Date) - $t).TotalSeconds -lt 20) { Start-Sleep -Milliseconds 250 }; $p }
function Save($name, $obj) { $f = "$res\$name"; [IO.File]::WriteAllText($f, ($obj | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false)); "-> $f" }

function WslHelper { if ($Helper) { $env:AGM_HELPER_BIN = '/tmp/agm-d97/agm-helper' } }
function StepsEnv([string[]]$steps) { $env:AGM_TEST_SCRIPT = $steps -join ','; $env:AGM_TEST_STEP_MS = "$StepMs" }
function PingWatch([int]$appPid, [scriptblock]$until, [int]$maxSec) { # ping de UI (WM_NULL) hasta que $until sea verdadero
  $h = MainWin $appPid; $max = 0.0; $n = 0; $sum = 0.0; $slow = 0; $t = Get-Date; $slowAt = @()
  while (((Get-Date) - $t).TotalSeconds -lt $maxSec) { $p = [S79]::PingMs($h); $n++; $sum += $p; if ($p -gt $max) { $max = $p }; if ($p -gt 50) { $slow++; $slowAt += "$(NowMs):$([math]::Round($p))ms" }; if (& $until) { break }; Start-Sleep -Milliseconds 15 }
  [ordered]@{ pings = $n; ping_max_ms = [math]::Round($max, 2); ping_mean_ms = [math]::Round($sum / [math]::Max(1, $n), 3); pings_over_50ms = $slow; slow_at = $slowAt }
}
function LogCount([string]$pat) { @(Get-Content $LOG -ErrorAction SilentlyContinue | Where-Object { $_ -match $pat }).Count }
switch ($What) {
  'idle' {
    Prep; WslHelper
    $S = 'agm-d97-b'
    WslS @"
tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; mkdir -p /tmp/$S/p1; cd /tmp/$S/p1
seq -f 'f%05g.txt' 1 1500 | xargs touch
"@ | Out-Null
    $leaf = { param($i) "{`"t`":`"leaf`",`"id`":$i}" }
    $col = { param($a, $b, $c) "{`"t`":`"split`",`"axis`":`"v`",`"ratio`":333333,`"a`":$(& $leaf $a),`"b`":{`"t`":`"split`",`"axis`":`"v`",`"ratio`":500000,`"a`":$(& $leaf $b),`"b`":$(& $leaf $c)}}" }
    $panes = (0..5 | ForEach-Object { "{`"id`":$_,`"session`":`"b1-$_`",`"kind`":`"bash`"}" }) -join ','
    $layout = "{`"root`":{`"t`":`"split`",`"axis`":`"h`",`"ratio`":500000,`"a`":$(& $col 0 1 2),`"b`":$(& $col 3 4 5)},`"focus`":0,`"next`":6,`"panes`":[$panes]}"
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"p1`",`"cwd`":`"/tmp/$S/p1`",`"origin`":`"/tmp/$S/p1`",`"session`":`"b1-0`",`"cmd`":`"bash`",`"layout`":$layout}],`"active`":0,`"tree_hidden`":false}"
    $steps = if ($NoSel) { @('nop', 'nop', 'nop') } else { @('nop', 'nop', 'selclick:f00001.txt', 'selclick:f01000.txt:shift', 'selstate') }
    StepsEnv $steps; $env:AGM_TEST_STEP_MS = '4000'
    $job = Start-Job -ScriptBlock { param($S) Start-Sleep 22; "for s in 0 1 2 3 4 5; do tmux -L $S send-keys -t `"=b1-`$s:`" 'clear; seq 1 3000' Enter; done`n#" | & wsl.exe -d Ubuntu -- bash -s } -ArgumentList $S
    $t0 = NowMs; $settle = 60
    & "$PSScriptRoot\idle.ps1" -Exe $Exe -Candidate agm -Route none -Variant "s79idle-$Tag" -Minutes $Minutes -SettleSeconds $settle -KeepRunning -OutDir $res -Notes "story 97: 6 terminales con historial + arbol 1500 filas, $(if ($NoSel) { 'SIN' } else { 'con 1000' }) seleccionados"
    $t1 = NowMs; Receive-Job $job -Wait -AutoRemoveJob | Out-Null
    $app = (MyApps | Select-Object -First 1).ProcessId
    $selLog = @(Get-Content $LOG | Where-Object { $_ -match 'sel-bench' } | ForEach-Object { ($_ -split '\] ', 2)[1] })
    $sum = [ordered]@{ tag = $Tag; exe = $Exe; sin_seleccion = [bool]$NoSel; minutes = $Minutes; idle_stats = (Stats ($t0 + $settle * 1000) $t1); sel_log = $selLog }
    "reposo: $($sum.idle_stats | ConvertTo-Json -Compress)"; $selLog
    PShot $app "$res\dev97-idle-$Tag.png"
    KillMine; WslS "tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; true" | Out-Null
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    Save "dev97-idle-$Tag.json" $sum
  }
  'sel' {
    Prep; WslHelper
    $S = 'agm-d97-s'; $dir = "/tmp/agm-d97/sel$Rows"
    $lastName = 'f{0:D6}.txt' -f $Rows
    WslS "tmux -L $S kill-server 2>/dev/null; test -e $dir/$lastName || (rm -rf $dir; mkdir -p $dir; cd $dir; seq -f 'f%06g.txt' 1 $Rows | xargs touch); ls $dir | wc -l" | Out-Null
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"sel`",`"cwd`":`"$dir`",`"origin`":`"$dir`",`"session`":`"s-0`",`"cmd`":`"bash`"}],`"active`":0,`"tree_hidden`":false}"
    $first = 'f000001.txt'; $last = $lastName; $mid = 'f{0:D6}.txt' -f [int]($Rows / 2)
    $steps = @('nop', 'nop', 'nop', 'nop')
    foreach ($k in 1..5) { $steps += @('selall', 'selclear', "selclick:$first", "selclick:${last}:shift", "selclick:${mid}:ctrl", 'selclear') }
    $steps += @('nop', 'nop')
    StepsEnv $steps
    $p = Launch @(); $app = $p.Id
    $w = PingWatch $app { ((LogCount 'script: selclear') -ge 10 -and (LogCount 'sel-bench pintado') -ge 25) -or $p.HasExited } ([int](($StepMs * ($steps.Count + 3)) / 1000 + 30))
    Start-Sleep 2
    $log = @(Get-Content $LOG)
    $ops = @($log | Where-Object { $_ -match 'sel-bench (selall|selclear|selclick): ([\d.]+) ms; filas=(\d+) seleccionadas=(\d+)' } | ForEach-Object { $m = [regex]::Match($_, 'sel-bench (\w+): ([\d.]+) ms; filas=(\d+) seleccionadas=(\d+)'); [pscustomobject]@{ op = $m.Groups[1].Value; ms = [double]$m.Groups[2].Value; filas = [int]$m.Groups[3].Value; sel = [int]$m.Groups[4].Value } })
    $pint = @($log | Where-Object { $_ -match 'sel-bench pintado: ([\d.]+) ms' } | ForEach-Object { [double]([regex]::Match($_, 'pintado: ([\d.]+) ms').Groups[1].Value) })
    $filas = @($log | Where-Object { $_ -match 'sel-bench filas: ([\d.]+) ms' } | ForEach-Object { [double]([regex]::Match($_, 'filas: ([\d.]+) ms').Groups[1].Value) })
    PShot $app "$res\dev97-sel$Rows-$Tag.png"
    $by = $ops | Group-Object { if ($_.op -eq 'selclick') { "selclick->sel$($_.sel)" } else { $_.op } }
    $sum = [ordered]@{ tag = $Tag; exe = $Exe; rows = $Rows; ops = $ops; ui = $w; paint_ms = $pint; build_rows_ms = $filas
      resumen = @($by | ForEach-Object { [ordered]@{ caso = $_.Name; n = $_.Count; ms_max = ($_.Group | Measure-Object ms -Maximum).Maximum; ms_mean = [math]::Round(($_.Group | Measure-Object ms -Average).Average, 3) } }) }
    $sum.resumen | ForEach-Object { "$($_.caso): n=$($_.n) max=$($_.ms_max) ms media=$($_.ms_mean) ms" }
    "pintado accion->filas: max $(($pint | Measure-Object -Maximum).Maximum) ms; construir filas: max $(($filas | Measure-Object -Maximum).Maximum) ms; UI: $($w | ConvertTo-Json -Compress)"
    KillMine; WslS "tmux -L $S kill-server 2>/dev/null; true" | Out-Null
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    Save "dev97-sel$Rows-$Tag.json" $sum
  }
  'ops' {
    Prep; WslHelper
    $S = 'agm-d97-o'; $dir = '/tmp/agm-d97/ops'
    WslS "tmux -L $S kill-server 2>/dev/null; rm -rf $dir; mkdir -p $dir/src $dir/dest; cd $dir/src; seq -f 'agm-d97-%05g.txt' 1 $Files | xargs touch; ls | wc -l" | Out-Null
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"ops`",`"cwd`":`"$dir`",`"origin`":`"$dir`",`"session`":`"o-0`",`"cmd`":`"bash`"}],`"active`":0,`"tree_hidden`":false}"
    $f1 = 'src/agm-d97-00001.txt'; $fN = 'src/agm-d97-{0:D5}.txt' -f $Files
    $d1 = 'dest/agm-d97-00001.txt'; $dN = 'dest/agm-d97-{0:D5}.txt' -f $Files
    $steps = @('nop', 'nop', 'expand:src', 'expand:dest', 'nop', "selclick:$f1", "selclick:${fN}:shift", 'selstate', 'seldrop:dest') + @('nop') * 10 + @('selstate', "selclick:$d1", "selclick:${dN}:shift", 'selstate', 'seldelete', 'treedlg:1') + @('nop') * 10 + @('selstate')
    StepsEnv $steps
    $p = Launch @(); $app = $p.Id
    $c0 = TreeCpu $app; $t0 = NowMs
    $w = PingWatch $app { (LogCount 'sel-bench selstate') -ge 4 -or $p.HasExited } ([int](($StepMs * ($steps.Count + 3)) / 1000 + 30))
    $t1 = NowMs; $c1 = TreeCpu $app
    Start-Sleep 2
    $log = @(Get-Content $LOG)
    $key = @($log | Where-Object { $_ -match 'arbol-ops:|sel-bench (selstate|seldelete)|script: (seldrop|seldelete|treedlg|selclick)' } | ForEach-Object { $a = $_ -split '\] ', 2; $b = $a[1]; if ($b.Length -gt 200) { $b = $b.Substring(0, 200) + '...' }; $a[0] + '] ' + $b })
    $left = (WslS "ls $dir/src | wc -l; ls $dir/dest | wc -l") -split "`n"
    PShot $app "$res\dev97-ops-$Tag.png"
    $sum = [ordered]@{ tag = $Tag; exe = $Exe; files = $Files; helper_aislado = [bool]$Helper; ui = $w; app_cpu_s = [math]::Round($c1 - $c0, 2); secs = [math]::Round(($t1 - $t0) / 1000.0, 1); en_src_dest_al_final = $left; log = $key }
    $key | Select-Object -Last 14; "UI: $($w | ConvertTo-Json -Compress); src/dest al final: $($left -join '/')"
    KillMine; WslS "tmux -L $S kill-server 2>/dev/null; rm -rf $dir; true" | Out-Null
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    Save "dev97-ops-$Tag.json" $sum
  }
  'opswin' {
    # Mover 2000 archivos en una raiz de WINDOWS (C:\Users\angel\dev\agm-d97-files\ops). Solo mover: borrar iria a la Papelera del usuario.
    Prep; WslHelper
    $S = 'agm-d97-w'; $dir = "$WinFiles\ops"
    Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$dir\src", "$dir\dest" -Force | Out-Null
    1..$Files | ForEach-Object { [IO.File]::WriteAllBytes(('{0}\src\agm-d97-{1:D5}.txt' -f $dir, $_), [byte[]]@()) }
    WslS "tmux -L $S kill-server 2>/dev/null; true" | Out-Null
    $originJ = $dir.Replace('\', '\\')
    WriteState "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"ops`",`"cwd`":`"/mnt/c/Users/angel/dev/agm-d97-files/ops`",`"origin`":`"$originJ`",`"session`":`"w-0`",`"cmd`":`"bash`"}],`"active`":0,`"tree_hidden`":false}"
    $f1 = 'src/agm-d97-00001.txt'; $fN = 'src/agm-d97-{0:D5}.txt' -f $Files
    $steps = @('nop', 'nop', 'expand:src', 'expand:dest', 'nop', "selclick:$f1", "selclick:${fN}:shift", 'selstate', 'seldrop:dest') + @('nop') * 8 + @('selstate')
    StepsEnv $steps
    $p = Launch @(); $app = $p.Id
    $c0 = TreeCpu $app; $t0 = NowMs
    $w = PingWatch $app { (LogCount 'sel-bench selstate') -ge 2 -or $p.HasExited } ([int](($StepMs * ($steps.Count + 3)) / 1000 + 30))
    $t1 = NowMs; $c1 = TreeCpu $app
    Start-Sleep 2
    $log = @(Get-Content $LOG)
    $key = @($log | Where-Object { $_ -match 'arbol-ops:|sel-bench selstate|script: (seldrop|selclick)' } | ForEach-Object { $a = $_ -split '\] ', 2; $b = $a[1]; if ($b.Length -gt 200) { $b = $b.Substring(0, 200) + '...' }; $a[0] + '] ' + $b })
    $left = @((Get-ChildItem "$dir\src").Count, (Get-ChildItem "$dir\dest").Count)
    $sum = [ordered]@{ tag = $Tag; exe = $Exe; files = $Files; ui = $w; app_cpu_s = [math]::Round($c1 - $c0, 2); en_src_dest_al_final = $left; log = $key }
    $key | Select-Object -Last 8; "UI: $($w | ConvertTo-Json -Compress); src/dest al final: $($left -join '/')"
    KillMine; Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
    Save "dev97-opswin-$Tag.json" $sum
  }
  'nfr5' {
    # throughput.ps1 abre su propia app; con AGM_TEST_SCRIPT (hooks) se intenta dejar el arbol con seleccion durante el cat/seq.
    Prep; WslHelper
    $ErrorActionPreference = 'Continue'   # common.ps1 fija Stop y el kill-server de throughput.ps1 escribe en stderr
    $env:AGM_TEST_SCRIPT = if ($NoSel) { 'nop' } else { 'nop,nop,selall,selstate' }; $env:AGM_TEST_STEP_MS = '1500'
    & "$PSScriptRoot\throughput.ps1" -Reps 3 -Only tmux -Exe $Exe -Variant "dev97-$Tag" -OutDir $res -Socket 'agm-d97-t' 2>&1 | Out-String -Stream
    Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
  }
}
