<#
 s83-run.ps1 - Story 83 (cierre v1.5): orquesta las mediciones NFR con binarios base (v1.4, master 2a8689b) y nuevo (v1.5, HEAD) ALTERNADOS,
 como s66-run{1,2,3}.ps1. Binarios en %TEMP%\agm-d83-{base,new}\agcia.exe (release sin test-hooks: usan el helper INSTALADO, el
 mismo para los dos; AGM_HELPER_BIN se ignora). Estado, LOCALAPPDATA y sockets tmux propios (agm-d83-*). Sin entrada inyectada:
 ningún escenario de aquí pulsa teclas ni mueve el ratón (gate38 latency usa `--bench latency` interno); la única entrada inyectada de la 83 está en s83-hover.ps1.
   .\s83-run.ps1 -What latency [-Rounds 5]     # NFR-2
   .\s83-run.ps1 -What nfr [-Rounds 4]         # NFR-7 (mvp) + NFR-1 (startup) + NFR-4/10 (ram), 10 paneles claude
   .\s83-run.ps1 -What idle [-Rounds 3]        # NFR-6, 6 claude, 5 min
   .\s83-run.ps1 -What noconsole               # FR-32 (solo nuevo)
   .\s83-run.ps1 -What cat [-Rounds 3]         # NFR-5 `cat`/`seq` con tmux sin Ctrl, base/nuevo alternados
#>
param([Parameter(Mandatory)][string]$What, [int]$Rounds = 3, [int]$First = 1)
$B = "$env:TEMP\agm-d83-base\agcia.exe"; $N = "$env:TEMP\agm-d83-new\agcia.exe"
$S = $PSScriptRoot
$D = "$env:TEMP\agm-d83-mvp"
switch ($What) {
  'latency' { & "$S\gate38.ps1" -What latency -Base $B -New $N -Rounds $Rounds -Tag 's83' -Root "$env:TEMP\agm-d83-g" }
  'nfr' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== ronda $r $v $(Get-Date -Format HH:mm:ss)"
      foreach ($w in 'mvp', 'startup', 'ram') { & "$S\s83-cierre.ps1" -What $w -Exe $exe -Tag "s83-$v-r$r" -Dir $D -Socket 'agm-d83-m' 2>&1 | Out-String -Stream | Select-Object -Last 12 }
      & "$S\s83-cierre.ps1" -What clean -Dir $D -Socket 'agm-d83-m'
    } }
  }
  'idle' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== idle ronda $r $v $(Get-Date -Format HH:mm:ss)"
      & "$S\s83-idle.ps1" -Exe $exe -Runs 1 -Tag "s83-$v-r$r-claude6" -Root "$env:TEMP\agm-d83-idle" 2>&1 | Out-String -Stream
    } }
  }
  'cat' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== cat ronda $r $v $(Get-Date -Format HH:mm:ss)"
      $ErrorActionPreference = 'Continue'
      & "$S\s83-throughput.ps1" -Reps 3 -Only tmux -Exe $exe -Variant "s83-$v-r$r" -OutDir "$S\results" -Socket 'agm-d83-t' 2>&1 | Out-String -Stream
    } }
  }
  'noconsole' {
    foreach ($sc in 'cold', 'killhelper') {
      & "$S\noconsole.ps1" -Exe $N -HelperBin '/tmp/agm-d83/agm-helper' -Seconds 30 -Scenario $sc -Root "$env:TEMP\agm-d83-nc" -SockName 'agm-d83-nc' -Out "$S\results\noconsole-s83-$sc.json" 2>&1 | Out-String -Stream | Select-Object -Last 8
    }
  }
}
