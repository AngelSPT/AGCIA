param([Parameter(Mandatory)][string]$What, [int]$Rounds = 3, [int]$First = 1)
$env:AGM_HELPER_BIN = '/tmp/agm-s66/agm-helper'
$B = "$env:TEMP\agm-s66-base\agcia.exe"; $N = "$env:TEMP\agm-s66-new\agcia.exe"
$S = 'C:\Users\angel\dev\agm-s66\bench'
$D = "$env:TEMP\agm-s66-mvp"
switch ($What) {
  'nfr' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== ronda $r $v $(Get-Date -Format HH:mm:ss)"
      foreach ($w in 'mvp', 'startup', 'ram') { & "$S\s66-cierre.ps1" -What $w -Exe $exe -Tag "s66-$v-r$r" -Dir $D -Socket 's66m' 2>&1 | Out-String -Stream | Select-Object -Last 12 }
      & "$S\s66-cierre.ps1" -What clean -Dir $D -Socket 's66m'
    } }
  }
  'idle' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base', 'new') {
      $exe = if ($v -eq 'base') { $B } else { $N }
      "=== idle ronda $r $v $(Get-Date -Format HH:mm:ss)"
      & "$S\s66-idle.ps1" -Exe $exe -Runs 1 -Tag "s66-$v-r$r-claude6" -Root "$env:TEMP\agm-s66-idle" 2>&1 | Out-String -Stream
    } }
  }
}
