<#
 idle43.ps1 - NFR-6 de la story 43: idle.ps1 con 6 `claude` (6 pestañas restauradas de un state.json de prueba), 5 min, binarios -Base y -New
 ALTERNADOS (como idle24.ps1 pero con dos exe). Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y socket propio dev43i.
   .\idle43.ps1 -Base C:\x\base\agcia.exe -New C:\x\new\agcia.exe -Rounds 3 -Tag dev43-claude6
#>
param([Parameter(Mandatory)][string]$Base, [Parameter(Mandatory)][string]$New, [int]$Rounds = 3, [string]$Tag = 'dev43-claude6', [string]$Root = 'C:\Users\angel\dev\dev43-idle', [int]$Minutes = 5)
$sock = 'dev43i'
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/dev43i/p1 /tmp/dev43i/p2 /tmp/dev43i/p3 /tmp/dev43i/p4 /tmp/dev43i/p5 /tmp/dev43i/p6' | Out-Null
try {
  foreach ($r in 1..$Rounds) { foreach ($v in 'base','new') {
    $exe = if ($v -eq 'base') { $Base } else { $New }
    wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
    Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
    $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
    $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/dev43i/p$_`",`"origin`":`"/tmp/dev43i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"claude`"}" }) -join ','
    Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":true}" -Encoding ASCII
    "carga CPU host antes: {0:N1} %" -f (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
    & "$PSScriptRoot\idle.ps1" -Exe $exe -Candidate agm -Route none -Variant "$Tag-$v-r$r" -Minutes $Minutes -SettleSeconds 40 -OutDir "$PSScriptRoot\results" -Notes "story 43 NFR-6: 6 claude, $Minutes min, $v alternado, ronda $r"
    wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
    Start-Sleep 3
  } }
} finally {
  wsl.exe -d Ubuntu -- bash -c "tmux -L $sock kill-server 2>/dev/null; rm -rf /tmp/dev43i" | Out-Null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
}
