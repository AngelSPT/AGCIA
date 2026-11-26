<#
 s75-run.ps1 - Story 75 (cierre v1.3): orquesta las mediciones NFR con binarios base (v1.2, 19db9ba) y nuevo (v1.3) ALTERNADOS,
 como s66-run{1,2,3}.ps1. Binarios en %TEMP%\agm-d75-{base,new}\agcia.exe (release sin test-hooks: usan el helper INSTALADO, el
 mismo para los dos; AGM_HELPER_BIN se ignora). Estado, LOCALAPPDATA y sockets tmux propios (agm-d75-*). Sin entrada inyectada:
 ningún escenario de aquí pulsa teclas ni mueve el ratón (gate38 latency usa `--bench latency` interno).
   .\s75-run.ps1 -What latency [-Rounds 5]     # NFR-2
   .\s75-run.ps1 -What nfr [-Rounds 4]         # NFR-7 (mvp) + NFR-1 (startup) + NFR-4/10 (ram), 10 paneles claude
   .\s75-run.ps1 -What idle [-Rounds 3]        # NFR-6, 6 claude, 5 min
   .\s75-run.ps1 -What noconsole               # FR-32 (solo nuevo)
#>
param([Parameter(Mandatory)][string]$What, [int]$Rounds = 3, [int]$First = 1)
$B = "$env:TEMP\agm-d75-base\agcia.exe"; $N = "$env:TEMP\agm-d75-new\agcia.exe"
$S = $PSScriptRoot
$D = "$env:TEMP\agm-d75-mvp"
switch ($What) {
  'latency' { & "$S\gate38.ps1" -What latency -Base $B -New $N -Rounds $Rounds -Tag 's75' -Root "$env:TEMP\agm-d75-g" }
  'nfr' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== ronda $r $v $(Get-Date -Format HH:mm:ss)"
      foreach ($w in 'mvp', 'startup', 'ram') { & "$S\s75-cierre.ps1" -What $w -Exe $exe -Tag "s75-$v-r$r" -Dir $D -Socket 'agm-d75-m' 2>&1 | Out-String -Stream | Select-Object -Last 12 }
      & "$S\s75-cierre.ps1" -What clean -Dir $D -Socket 'agm-d75-m'
    } }
  }
  'idle' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== idle ronda $r $v $(Get-Date -Format HH:mm:ss)"
      & "$S\s75-idle.ps1" -Exe $exe -Runs 1 -Tag "s75-$v-r$r-claude6" -Root "$env:TEMP\agm-d75-idle" 2>&1 | Out-String -Stream
    } }
  }
  'noconsole' {
    foreach ($sc in 'cold', 'killhelper') {
      & "$S\noconsole.ps1" -Exe $N -HelperBin '/tmp/agm-d75/agm-helper' -Seconds 30 -Scenario $sc -Root "$env:TEMP\agm-d75-nc" -SockName 'agm-d75-nc' -Out "$S\results\noconsole-s75-$sc.json" 2>&1 | Out-String -Stream | Select-Object -Last 8
    }
  }
}
