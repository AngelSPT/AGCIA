<#
 dev97-run.ps1 - Story 97 (cierre v1.6): orquesta las mediciones NFR con binarios ALTERNADOS, como s83-run.ps1.
   base  = %TEMP%\agm-d97-base\agcia.exe   v1.5 (65bf709) release (tiene el bench incluido: --bench latency/throughput sin test-hooks)
   new   = %TEMP%\agm-d97-new\agcia.exe    v1.6 release PURO (R67: sin simbolos de bench) - NFR-1/4/6/7
   hooks = %TEMP%\agm-d97-hooks\agcia.exe  v1.6 release con --features test-hooks - NFR-2 y NFR-5 (el bench solo existe aqui desde FR-79)
 Estado, LOCALAPPDATA y sockets tmux propios (agm-d97-*). DESVIACION: sin `claude` real; el sustituto bench/dev97-claude-stub.sh (TUI ocioso)
 hace de `claude` en los escenarios de 6/10 paneles (-What setup lo instala en /tmp/agm-d97/bin/claude).
   .\dev97-run.ps1 -What setup
   .\dev97-run.ps1 -What latency [-Rounds 5]   # NFR-2: gate38 latency, base (v1.5) vs hooks (v1.6), n=200 x Rounds
   .\dev97-run.ps1 -What nfr [-Rounds 3]       # NFR-7 (mvp) + NFR-1 (startup n=10) + NFR-4/10 (ram), 10 paneles, base/new alternados
   .\dev97-run.ps1 -What idle [-Rounds 3]      # NFR-6, 6 paneles, 5 min, base/new alternados
   .\dev97-run.ps1 -What cat [-Rounds 3]       # NFR-5 `cat`/`seq` con tmux, base vs hooks
   .\dev97-run.ps1 -What noconsole             # FR-32 (binario hooks + copia aislada del helper instalado: /tmp/agm-d97/agm-helper)
   .\dev97-run.ps1 -What bars [-Rounds 2]      # FR-73 AC3: 6 terminales con salida continua (CPU de la app), base/new
   .\dev97-run.ps1 -What ramhist [-Rounds 3]   # FR-73 AC4: RAM por panel tras 40 000 lineas con tmux, base/new
   .\dev97-run.ps1 -What pool|lat3|tree|lock|open  # NFR-7 pool 4/10; NFR-2 v1.4/v1.5/v1.6; FR-72 arbol 50 000; FR-73 lock; FR-71
#>
param([Parameter(Mandatory)][string]$What, [int]$Rounds = 3, [int]$First = 1)
$T = $env:TEMP
$B = "$T\agm-d97-base\agcia.exe"; $N = "$T\agm-d97-new\agcia.exe"; $H = "$T\agm-d97-hooks\agcia.exe"
$S = $PSScriptRoot
$D = "$T\agm-d97-mvp"
function Host97 { "host: carga CPU {0:N1} %, WSL loadavg {1}" -f (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime, ((wsl.exe -d Ubuntu -- cat /proc/loadavg) -join '') }
switch ($What) {
  'setup' {
    $stub = (Get-Content "$S\dev97-claude-stub.sh" -Raw) -replace "`r", ''
    ($stub + "`n#") | Set-Content "$T\agm-d97-stub.sh" -NoNewline -Encoding ASCII
    wsl.exe -d Ubuntu -- bash -c "mkdir -p /tmp/agm-d97/bin && tr -d '\r' < /mnt/c/Users/angel/AppData/Local/Temp/agm-d97-stub.sh > /tmp/agm-d97/bin/claude && chmod +x /tmp/agm-d97/bin/claude && cp /home/angel/.local/bin/agm-helper /tmp/agm-d97/agm-helper && ls -l /tmp/agm-d97/bin/claude"
    Remove-Item "$T\agm-d97-stub.sh" -ErrorAction SilentlyContinue
  }
  'latency' { & "$S\gate38.ps1" -What latency -Base $B -New $H -Rounds $Rounds -First $First -Tag 'd97' -Root "$T\agm-d97-g" }
  'nfr' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== ronda $r $v $(Get-Date -Format HH:mm:ss) $(Host97)"
      foreach ($w in 'mvp', 'startup', 'ram') { & "$S\dev97-cierre.ps1" -What $w -Exe $exe -Tag "d97-$v-r$r" -Dir $D -Socket 'agm-d97-m' 2>&1 | Out-String -Stream | Select-Object -Last 12 }
      & "$S\dev97-cierre.ps1" -What clean -Dir $D -Socket 'agm-d97-m'
    } }
  }
  'idle' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== idle ronda $r $v $(Get-Date -Format HH:mm:ss) $(Host97)"
      & "$S\dev97-idle.ps1" -Exe $exe -Runs 1 -Tag "d97-$v-r$r-claude6" -Root "$T\agm-d97-idle" 2>&1 | Out-String -Stream
    } }
  }
  'cat' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'hooks') {
      $exe = if ($v -eq 'base') { $B } else { $H }
      "=== cat ronda $r $v $(Get-Date -Format HH:mm:ss) $(Host97)"
      $ErrorActionPreference = 'Continue'
      & "$S\dev97-throughput.ps1" -Reps 3 -Only tmux -Exe $exe -Variant "d97-$v-r$r" -OutDir "$S\results" -Socket 'agm-d97-t' 2>&1 | Out-String -Stream
    } }
  }
  'noconsole' {
    foreach ($sc in 'cold', 'killhelper') {
      & "$S\noconsole.ps1" -Exe $H -HelperBin '/tmp/agm-d97/agm-helper' -Seconds 30 -Scenario $sc -Root "$T\agm-d97-nc" -SockName 'agm-d97-nc' -Out "$S\results\noconsole-d97-$sc.json" 2>&1 | Out-String -Stream | Select-Object -Last 8
    }
  }
  'bars' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== bars ronda $r $v $(Get-Date -Format HH:mm:ss) $(Host97)"
      & "$S\dev97-v13.ps1" -What bars -Exe $exe -Tag "$v-r$r" -Minutes 3 -BurstSec 60 2>&1 | Out-String -Stream
    } }
  }
  'ramhist' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== ramhist ronda $r $v $(Get-Date -Format HH:mm:ss) $(Host97)"
      & "$S\dev97-ramhist.ps1" -Exe $exe -Tag "$v-r$r" 2>&1 | Out-String -Stream
    } }
  }
  'pool' {   # NFR-7 con START_POOL 4 (por defecto) frente a 10 (AGM_START_POOL), release puro, alternados
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($pool in 4, 10) {
      $env:AGM_START_POOL = "$pool"
      "=== pool ronda $r pool=$pool $(Get-Date -Format HH:mm:ss) $(Host97)"
      & "$S\dev97-cierre.ps1" -What mvp -Exe $N -Tag "d97-pool$pool-r$r" -Dir $D -Socket 'agm-d97-m' 2>&1 | Out-String -Stream | Select-Object -Last 8
      & "$S\dev97-cierre.ps1" -What clean -Dir $D -Socket 'agm-d97-m'
      Remove-Item Env:AGM_START_POOL -ErrorAction SilentlyContinue
    } }
  }
  'lat3' {   # NFR-2 en tres versiones alternadas: v1.4 (si existe %TEMP%\agm-d97-v14), v1.5 (base) y v1.6 (hooks); n=200
    $V14 = "$T\agm-d97-v14\agcia.exe"
    $vars = @(@{ n = 'v15'; exe = $B }, @{ n = 'v16'; exe = $H }); if (Test-Path $V14) { $vars = @(@{ n = 'v14'; exe = $V14 }) + $vars }
    $env:LOCALAPPDATA = "$T\agm-d97-g\local"; $env:AGM_STATE_DIR = "$T\agm-d97-g\state"; New-Item -ItemType Directory $env:LOCALAPPDATA, $env:AGM_STATE_DIR -Force | Out-Null
    foreach ($r in $First..($First + $Rounds - 1)) { $order = if ($r % 2 -eq 0) { @($vars[($vars.Count - 1)..0]) } else { $vars }; foreach ($v in $order) {   # orden invertido en las rondas pares (sin sesgo de orden)
      $out = "$S\results\agm-none-latency-d97l3-$($v.n)-r$r.json"; Remove-Item $out -ErrorAction SilentlyContinue
      $p = Start-Process -FilePath $v.exe -ArgumentList '--cmd', 'bash', '--no-tmux', '--socket', 'agm-d97-l', '--bench', 'latency', '--n', '200', '--out', $out -PassThru
      $sw = [Diagnostics.Stopwatch]::StartNew()
      while (-not (Test-Path $out) -and $sw.Elapsed.TotalSeconds -lt 150 -and -not $p.HasExited) { Start-Sleep -Milliseconds 500 }
      Start-Sleep -Milliseconds 500
      if (Test-Path $out) { $j = Get-Content $out -Raw | ConvertFrom-Json; "{0} r{1}: n={2} total p50={3} p95={4} | app p50={5} p95={6} | carga={7:N0}%" -f $v.n, $r, $j.n, $j.p50, $j.p95, $j.app_p50, $j.app_p95, (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime } else { "{0} r{1}: SIN RESULTADO" -f $v.n, $r }
      if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
      Start-Sleep -Seconds 2
    } }
  }
  'tree' {   # FR-72 AC2: arbol de 50 000 entradas con helper nuevo (incremental) y con el helper anterior a v1.6 (relista completa)
    $wsp = '/mnt/' + $S.Substring(0, 1).ToLower() + $S.Substring(2).Replace('\', '/')
    wsl.exe -d Ubuntu -- bash "$wsp/dev97-mktree.sh" /tmp/agm-d97-tree50k
    $ex = "$T\agm-d97-ex\s97_cierre.exe"
    $bak = (wsl.exe -d Ubuntu -- bash -c 'ls /home/angel/.local/bin/agm-helper.pre-v1-6-*' | Select-Object -First 1)
    foreach ($r in 1..2) {
      "=== helper nuevo (tree_depth) rep $r $(Host97)"
      $env:AGM_HELPER_BIN = '/tmp/agm-d97/agm-helper'   # copia aislada del helper instalado (v1.6, con tree_depth)
      & $ex tree Ubuntu /tmp/agm-d97-tree50k d50 10 2>&1
      "=== helper anterior ($bak) rep $r $(Host97)"
      $env:AGM_HELPER_BIN = $bak
      & $ex tree Ubuntu /tmp/agm-d97-tree50k d50 10 2>&1
      Remove-Item Env:AGM_HELPER_BIN -ErrorAction SilentlyContinue
    }
    wsl.exe -d Ubuntu -- bash -c "rm -rf /tmp/agm-d97-tree50k"
  }
  'lock' {   # FR-73 AC5: espera del paint por el lock mientras el lector avanza 100 MB
    $ex = "$T\agm-d97-ex\s97_cierre.exe"
    foreach ($r in 1..3) { "=== lock rep $r a 9 MB/s (ritmo del cat real) $(Host97)"; & $ex lock 100 9 2>&1 }
    "=== lock sin pausa (estres: lector ~20x mas rapido que la PTY real) $(Host97)"; & $ex lock 100 0 2>&1
  }
  'open' { & "$S\dev97-open.ps1" -Base $B -Hooks $H -Reps 5 -DelayMs 2000 -Tag 'd97' }
}
Host97
