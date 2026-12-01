<#
 dev117-run.ps1 - Story 117 (cierre v1.7): orquesta las mediciones NFR con binarios ALTERNADOS v1.6 / v1.7 (misma metodologia que dev97-run.ps1).
   v16new   = %TEMP%\agm-d117-v16new\agcia.exe     v1.6 release PURO (merge de la 97, 2408d66)
   v17new   = %TEMP%\agm-d117-v17new\agcia.exe     v1.7 release PURO (master) - NFR-1/4/6/7/10, temas, idle
   v16hooks = %TEMP%\agm-d117-v16hooks\agcia.exe   v1.6 release --features test-hooks - NFR-2/NFR-5 (el bench solo existe aqui, R67)
   v17hooks = %TEMP%\agm-d117-v17hooks\agcia.exe   v1.7 release --features test-hooks - NFR-2/NFR-5, conmutacion de temas, capturas
   ex\{s117_cierre,md_demo}.exe                    ejemplos de v1.7 (filtro de 50 000, manual de 100 KB)
 Estado, LOCALAPPDATA y sockets tmux propios (agm-d117-*). Sin `claude` real: sustituto bench/dev117-claude-stub.sh (-What setup).
   .\dev117-run.ps1 -What setup
   .\dev117-run.ps1 -What latency [-Rounds 5]   # NFR-2: gate38 latency, v16hooks vs v17hooks, n=200 x Rounds
   .\dev117-run.ps1 -What nfr [-Rounds 3]       # NFR-7 (mvp) + NFR-1 (startup n=10) + NFR-4/10 (ram), 10 paneles, v16/v17 alternados
   .\dev117-run.ps1 -What idle [-Rounds 3]      # NFR-6, 6 paneles, 5 min, v16/v17 alternados
   .\dev117-run.ps1 -What idletheme [-Rounds 1] # idle 5 min de v1.7 en cada tema (config.toml `theme`), 6 paneles
   .\dev117-run.ps1 -What cat [-Rounds 2]       # NFR-5 `cat`/`seq` con tmux, v16hooks vs v17hooks
   .\dev117-run.ps1 -What themes [-Rounds 3]    # 20 conmutaciones de tema con 10 terminales + RAM (dev117-themes.ps1)
   .\dev117-run.ps1 -What md                    # manual de 100 KB: primer cuadro, intervalo de cuadros, reposo; abrir manual
   .\dev117-run.ps1 -What filter                # filtro del arbol con 50 000 entradas (s117_cierre filter)
#>
param([Parameter(Mandatory)][string]$What, [int]$Rounds = 3, [int]$First = 1)
$T = $env:TEMP
$B = "$T\agm-d117-v16new\agcia.exe"; $N = "$T\agm-d117-v17new\agcia.exe"; $BH = "$T\agm-d117-v16hooks\agcia.exe"; $H = "$T\agm-d117-v17hooks\agcia.exe"
$EX = "$T\agm-d117-ex"
$S = $PSScriptRoot
$D = "$T\agm-d117-mvp"
$RES = "$S\results"
function Host117 { "host: carga CPU {0:N1} %, WSL loadavg {1}" -f (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime, ((wsl.exe -d Ubuntu -- cat /proc/loadavg) -join '') }
switch ($What) {
  'setup' {
    $stub = (Get-Content "$S\dev117-claude-stub.sh" -Raw) -replace "`r", ''
    ($stub + "`n#") | Set-Content "$T\agm-d117-stub.sh" -NoNewline -Encoding ASCII
    wsl.exe -d Ubuntu -- bash -c "mkdir -p /tmp/agm-d117/bin && tr -d '\r' < /mnt/c/Users/angel/AppData/Local/Temp/agm-d117-stub.sh > /tmp/agm-d117/bin/claude && chmod +x /tmp/agm-d117/bin/claude && ls -l /tmp/agm-d117/bin/claude"
    Remove-Item "$T\agm-d117-stub.sh" -ErrorAction SilentlyContinue
  }
  'latency' { & "$S\gate38.ps1" -What latency -Base $BH -New $H -Rounds $Rounds -First $First -Tag 'd117' -Root "$T\agm-d117-g" }
  'nfr' {
    foreach ($r in $First..($First + $Rounds - 1)) {
      $order = if ($r % 2 -eq 0) { 'new', 'base' } else { 'base', 'new' }   # rondas pares con el orden invertido
      foreach ($v in $order) {
        $exe = if ($v -eq 'base') { $B } else { $N }; $lbl = if ($v -eq 'base') { 'v16' } else { 'v17' }
        "=== ronda $r $lbl $(Get-Date -Format HH:mm:ss) $(Host117)"
        foreach ($w in 'mvp', 'startup', 'ram') { & "$S\dev117-cierre.ps1" -What $w -Exe $exe -Tag "d117-$lbl-r$r" -Dir $D -Socket 'agm-d117-m' 2>&1 | Out-String -Stream | Select-Object -Last 12 }
        & "$S\dev117-cierre.ps1" -What clean -Dir $D -Socket 'agm-d117-m'
      }
    }
  }
  'idle' {
    foreach ($r in $First..($First + $Rounds - 1)) {
      $order = if ($r % 2 -eq 0) { 'new', 'base' } else { 'base', 'new' }
      foreach ($v in $order) {
        $exe = if ($v -eq 'base') { $B } else { $N }; $lbl = if ($v -eq 'base') { 'v16' } else { 'v17' }
        "=== idle ronda $r $lbl $(Get-Date -Format HH:mm:ss) $(Host117)"
        & "$S\dev117-idle.ps1" -Exe $exe -Runs 1 -Tag "d117-$lbl-r$r-claude6" -Root "$T\agm-d117-idle" 2>&1 | Out-String -Stream
      }
    }
  }
  'idletheme' {
    foreach ($r in $First..($First + $Rounds - 1)) {
      foreach ($th in 'dark', 'light', 'vscode') {
        "=== idle tema $th ronda $r $(Get-Date -Format HH:mm:ss) $(Host117)"
        & "$S\dev117-idle.ps1" -Exe $N -Runs 1 -Theme $th -Tag "d117-v17-$th-r$r-claude6" -Root "$T\agm-d117-idle" 2>&1 | Out-String -Stream
      }
    }
  }
  'cat' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'v16', 'v17') {
      $exe = if ($v -eq 'v16') { $BH } else { $H }
      "=== cat ronda $r $v $(Get-Date -Format HH:mm:ss) $(Host117)"
      $ErrorActionPreference = 'Continue'
      & "$S\throughput.ps1" -Reps 3 -Only tmux -Exe $exe -Variant "d117-$v-r$r" -OutDir $RES -Socket 'agm-d117-t' 2>&1 | Out-String -Stream
    } }
  }
  'themes' { foreach ($r in $First..($First + $Rounds - 1)) { & "$S\dev117-themes.ps1" -Exe $H -Tag "d117-r$r" -OutDir $RES 2>&1 | Out-String -Stream } }
  'md' { & "$S\dev117-md.ps1" -Md "$S\docs\manual-usuario.md" -Exe "$EX\md_demo.exe" -OutDir $RES 2>&1 | Out-String -Stream }
  'filter' { 1..3 | ForEach-Object { & "$EX\s117_cierre.exe" filter } }
}
Host117
