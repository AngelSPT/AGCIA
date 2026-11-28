<#
 s83-nfr7.ps1 - Story 83: NFR-7 (restauracion de 10 paneles `claude`) repetido con el host lo mas en reposo posible (deuda E1 de la 79).
 Solo `mvp` de s83-cierre.ps1 (5 reaperturas + kill-server), base/nuevo ALTERNADOS; anota carga de CPU del host y de WSL antes de cada ronda.
   .\s83-nfr7.ps1 [-Rounds 4] [-Tag s83r]
#>
param([int]$Rounds = 4, [string]$Tag = 's83r')
$B = "$env:TEMP\agm-d83-base\agcia.exe"; $N = "$env:TEMP\agm-d83-new\agcia.exe"; $S = $PSScriptRoot; $D = "$env:TEMP\agm-d83-mvp"
foreach ($r in 1..$Rounds) { foreach ($v in 'base', 'new') {
  $exe = if ($v -eq 'base') { $B } else { $N }
  $load = (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
  $wsl = (wsl.exe -d Ubuntu -- cat /proc/loadavg) -join ''
  "=== ronda $r $v $(Get-Date -Format HH:mm:ss) cargaCPU=$load% loadavgWSL=$wsl"
  & "$S\s83-cierre.ps1" -What mvp -Exe $exe -Tag "$Tag-$v-r$r" -Dir $D -Socket 'agm-d83-m' 2>&1 | Out-String -Stream | Select-Object -Last 12
  & "$S\s83-cierre.ps1" -What clean -Dir $D -Socket 'agm-d83-m'
} }
