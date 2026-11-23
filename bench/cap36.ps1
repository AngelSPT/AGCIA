<#
 cap36.ps1 - D1 de QA 36: NFR-5 `cat` 100 MB (tmux) alternando base/nuevo en bloques, con la ventana en primer plano (fgkeep) y CPU (cpumon).
   .\cap36.ps1 -Base ...\base\agcia.exe -New ...\new\agcia.exe -Blocks 2 -Reps 10
#>
param([Parameter(Mandatory)][string]$Base, [Parameter(Mandatory)][string]$New, [int]$Blocks = 2, [int]$Reps = 10, [string]$Tag = 'dev36cap', [string]$Root = 'C:\Users\angel\dev\dev36-run')
$res = "$PSScriptRoot\results"
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
New-Item -ItemType Directory $env:AGM_STATE_DIR, $env:LOCALAPPDATA -Force | Out-Null
foreach ($b in 1..$Blocks) { foreach ($v in 'base', 'new') {
  $exe = if ($v -eq 'base') { $Base } else { $New }
  "carga CPU host antes: {0:N1} %" -f (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
  $fg = Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\fgkeep.ps1", '-MaxSeconds', '400' -PassThru -WindowStyle Hidden
  $cm = Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\cpumon.ps1", '-Out', "$res\$Tag-$v-b$b-cpu.txt" -PassThru -WindowStyle Hidden
  & "$PSScriptRoot\throughput.ps1" -Reps $Reps -Only tmux -Exe $exe -Variant "$Tag-$v-b$b" -OutDir $res -Socket dev36t | Select-String 'cat:|seq:'
  $cm.WaitForExit(20000) | Out-Null; if (-not $fg.HasExited) { Stop-Process -Id $fg.Id -Force }
  "$v b$b : " + (Get-Content "$res\$Tag-$v-b$b-cpu.txt" -ErrorAction SilentlyContinue)
} }
