<#
 qa32-ram.ps1 - QA 32: RAM (ram.ps1) alternando base y nuevo con 6 pestanas bash en repos git con agf (/tmp/qa32i/p1..p6) y los 6 arboles visitados
 (AGM_TEST_SCRIPT). Estado propio (-Root), socket qa32r, helper aislado. Requiere agcia.exe con --features test-hooks.
#>
param([int]$Rounds = 3, [string]$Root = 'C:\Users\angel\dev\qa32-ram', [string]$Out = 'C:\Users\angel\dev\agm-qa32\bench\results')
$sock = 'qa32r'
foreach ($r in 1..$Rounds) { foreach ($v in 'base','new') {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/qa32/agm-helper'
  $env:AGM_TEST_SCRIPT = 'activate:1,activate:2,activate:3,activate:4,activate:5,activate:0'; $env:AGM_TEST_STEP_MS = '3000'
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/qa32i/p$_`",`"origin`":`"/tmp/qa32i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"bash`"}" }) -join ','
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0}" -Encoding ASCII
  $exe = "C:\Users\angel\dev\qa32-st\agcia-$v.exe"
  & 'C:\Users\angel\dev\agm-qa32\bench\ram.ps1' -Exe $exe -Candidate agm -Route none -Terminals 6 -Variant "qa32-$v-r$r" -SettleSeconds 60 -OutDir $Out
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS, Env:AGM_HELPER_BIN -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 3
} }
