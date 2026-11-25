param([Parameter(Mandatory)][string]$What, [int]$Runs = 3, [string]$Tag = 's66')
$env:AGM_HELPER_BIN = '/tmp/agm-s66/agm-helper'
$B = "$env:TEMP\agm-s66-base\agcia.exe"; $N = "$env:TEMP\agm-s66-new\agcia.exe"
$S = 'C:\Users\angel\dev\agm-s66\bench'
switch ($What) {
  'latency' { & "$S\gate38.ps1" -What latency -Base $B -New $N -Rounds 5 -Tag $Tag -Root "$env:TEMP\agm-s66-g" }
}
