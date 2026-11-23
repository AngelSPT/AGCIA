<#
 qa31-idle.ps1 - QA 31: NFR-6 (CPU en reposo) con la instancia aislada (2 pestanas con `claude` real en reposo, hooks al helper aislado,
 el hilo del toast YA creado) usando idle.ps1 (% de un nucleo, wakeups por AGM_STATS). n = -Runs de -Minutes min tras -Settle s.
 Aislamiento como qa31-app.ps1 (estado propio, tmux -L qa31t, helper /tmp/qa31/helper-wrap.sh, CLAUDE_CONFIG_DIR=/tmp/qa31/cfg).
 Uso: qa31-idle.ps1 -Exe <agcia.exe> -Tag qa31-new -Runs 3 -Minutes 3 -Settle 30
#>
param([string]$Exe = 'C:\Users\angel\dev\qa31-run\agcia-th.exe', [string]$Tag = 'qa31-new', [int]$Runs = 3, [int]$Minutes = 3, [int]$Settle = 30,
  [string]$State = 'C:\Users\angel\dev\qa31\bench\state-a0.json', [string]$Out = 'C:\Users\angel\dev\qa31\bench\results')
$A = "$PSScriptRoot\qa31-app.ps1"
New-Item -ItemType Directory $Out -Force | Out-Null
foreach ($r in 1..$Runs) {
  "run $r carga host al inicio: $((Get-CimInstance Win32_Processor).LoadPercentage) %"
  & $A -Cmd stop | Out-Null; Start-Sleep 2
  $o = & $A -Cmd start -A "$Exe|$State"; $o
  $pidApp = [int](Get-Content 'C:\Users\angel\dev\qa31-in\pid.txt')
  & "$PSScriptRoot\idle.ps1" -RootPid $pidApp -ExeNames agcia.exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds $Settle -OutDir $Out -Notes "QA 31: 2 claude reales en reposo (haiku, config temporal), $Minutes min, run $r ($Tag)" | Select-Object -Last 3
  (& $A -Cmd log -A 40) | Select-String 'stats' | Select-Object -Last 3 | ForEach-Object { "run $r : $($_.Line)" }
  Copy-Item 'C:\Users\angel\dev\qa31-in\local\agm\logs\agm.log' "$Out\$Tag-run$r.agm.log" -Force
  "run $r carga host al final: $((Get-CimInstance Win32_Processor).LoadPercentage) %"
}
& $A -Cmd stop | Out-Null
