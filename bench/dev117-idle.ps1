<#
 dev117-idle.ps1 (story 117; copia de s83-idle.ps1, socket agm-d117-i) - NFR-6: idle.ps1 con 6 `claude` (6 pestañas restauradas de un state.json de prueba), 5 min, n repeticiones.
 DESVIACION (usuario: sin sesiones reales de claude): el `claude` de cada pestana es el sustituto bench/dev117-claude-stub.sh (TUI ocioso; dev117-run.ps1 lo instala en /tmp/agm-d117/bin/claude).
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y socket propio agm-d117-i; no toca estado ni sockets reales.
   .\idle24.ps1 -Exe C:\x\agcia.exe -Runs 3 -Tag dev24-claude6
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 3, [string]$Tag = 'dev24-claude6', [string]$Root = "$env:TEMP\agm-d117-idle", [int]$Minutes = 5, [string]$Theme = "")
$sock = 'agm-d117-i'
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/agm-d117-i/p1 /tmp/agm-d117-i/p2 /tmp/agm-d117-i/p3 /tmp/agm-d117-i/p4 /tmp/agm-d117-i/p5 /tmp/agm-d117-i/p6' | Out-Null
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/agm-d117-i/p$_`",`"origin`":`"/tmp/agm-d117-i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"env PATH=/tmp/agm-d117/bin:`$PATH claude`"}" }) -join ','
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":true}" -Encoding ASCII
  if ($Theme) { Set-Content "$Root\state\config.toml" "theme = `"$Theme`"`n" -Encoding ASCII }   # story 117: tema por config.toml (release puro)
  & "$PSScriptRoot\idle.ps1" -Exe $Exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds 40 -OutDir "$PSScriptRoot\results" -Notes "story 24 NFR-6: 6 claude (6 pestañas), $Minutes min, run $r"
  Get-Content "$Root\local\agm\logs\agm.log" | Select-String "stats renders" | Select-Object -Last 3 | ForEach-Object { "run $r : $($_.Line)" }
  $n = (wsl.exe -d Ubuntu -- tmux -L $sock list-sessions 2>$null | Measure-Object -Line).Lines
  "run $r : sesiones tmux vivas = $n"
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Start-Sleep 3
}
