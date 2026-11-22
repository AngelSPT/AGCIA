<#
 qa24-idle-dead.ps1 - QA 24 ronda 2: NFR-6 con 6 paneles MUERTOS (remain-on-exit, banda «Proceso terminado») restaurados de un state.json de prueba, 5 min, n repeticiones.
 Las 6 sesiones tmux muertas se crean con /tmp/qa24i/mk.sh (WSL) en el socket propio qa24i. Estado/log de prueba en -Root; no toca nada real.
   .\qa24-idle-dead.ps1 -Exe C:\x\agcia.exe -Runs 2
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 2, [string]$Tag = 'qa24-dead6', [string]$Root = 'C:\Users\angel\dev\qa24-idle', [int]$Minutes = 5, [string]$Mode = 'dead')
$sock = 'qa24i'
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  wsl.exe -d Ubuntu -- bash /tmp/qa24i/mk.sh $Mode
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/qa24i/p$_`",`"origin`":`"/tmp/qa24i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"bash`"}" }) -join ','
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":true}" -Encoding ASCII
  & "$PSScriptRoot\idle.ps1" -Exe $Exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds 40 -OutDir "$PSScriptRoot\results" -Notes "QA 24 r2 NFR-6: 6 paneles ($Mode), $Minutes min, run $r"
  Get-Content "$Root\local\agm\logs\agm.log" | Select-String "stats renders|proceso del panel terminado" | Select-Object -Last 4 | ForEach-Object { "run $r : $($_.Line)" }
  $n = (wsl.exe -d Ubuntu -- tmux -L $sock list-panes -a -F '#{pane_dead}' 2>$null | Where-Object { $_ -eq '1' } | Measure-Object).Count
  "run $r : paneles muertos al final = $n"
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Start-Sleep 3
}
