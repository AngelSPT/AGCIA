<#
 idle23.ps1 - NFR-6 de la story 23: idle.ps1 con 6 `claude` (6 pestañas restauradas de un state.json de prueba), 5 min, n repeticiones.
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y socket propio dev23i; no toca estado ni sockets reales.
   .\idle23.ps1 -Exe C:\x\agcia.exe -Runs 3 -Tag dev23-claude6
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 3, [string]$Tag = 'dev23-claude6', [string]$Root = 'C:\Users\angel\dev\dev23-idle', [int]$Minutes = 5)
$sock = 'dev23i'
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/dev23i/p1 /tmp/dev23i/p2 /tmp/dev23i/p3 /tmp/dev23i/p4 /tmp/dev23i/p5 /tmp/dev23i/p6' | Out-Null
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/dev23i/p$_`",`"origin`":`"/tmp/dev23i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"claude`"}" }) -join ','
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":true}" -Encoding ASCII
  & "$PSScriptRoot\idle.ps1" -Exe $Exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds 40 -OutDir "$PSScriptRoot\results" -Notes "story 23 NFR-6: 6 claude (6 pestañas), $Minutes min, run $r"
  $n = (wsl.exe -d Ubuntu -- tmux -L $sock list-sessions 2>$null | Measure-Object -Line).Lines
  "run $r : sesiones tmux vivas = $n"
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Start-Sleep 3
}
