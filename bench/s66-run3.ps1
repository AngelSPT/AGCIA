param([Parameter(Mandatory)][string]$What)
$N = "$env:TEMP\agm-s66-new\agcia.exe"
$S = 'C:\Users\angel\dev\agm-s66\bench'
$H = '/tmp/agm-s66/agm-helper'
switch ($What) {
  'noconsole' {
    foreach ($sc in 'cold', 'killhelper') {
      & "$S\noconsole.ps1" -Exe $N -HelperBin $H -Seconds 30 -Scenario $sc -Root "$env:TEMP\agm-s66-nc" -SockName 's66nc' -Out "$S\results\noconsole-s66-$sc.json" 2>&1 | Out-String -Stream | Select-Object -Last 8
    }
  }
}
