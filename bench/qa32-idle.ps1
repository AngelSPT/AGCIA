<#
 qa32-idle.ps1 - QA 32: NFR-6 con 6 `claude` en reposo, cada pestana en un repo git con PROJECT-STATE.md (agf) y TODOS los arboles abiertos
 (el gancho AGM_TEST_SCRIPT visita las 6 pestanas: asi hay 6 GitMonitor + 6 AgfMonitor vivos). Misma prueba para la base (-Exe base) y el candidato.
 Estado propio (-Root), socket qa32i, helper del worktree aislado (AGM_HELPER_BIN=/tmp/qa32/agm-helper). Requiere agcia.exe con --features test-hooks.
   .\qa32-idle.ps1 -Exe C:\x\agcia-new.exe -Runs 3 -Tag qa32-new
 -Hidden: arbol oculto (sin monitores).  -Old: sin AGM_HELPER_BIN (helper instalado, que no soporta git: fallo "pasajero", reintentos acotados).
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 3, [string]$Tag = 'qa32-new', [string]$Root = 'C:\Users\angel\dev\qa32-idle', [int]$Minutes = 5,
  [string]$Idle = 'C:\Users\angel\dev\agm-qa32\bench\idle.ps1', [string]$Out = 'C:\Users\angel\dev\agm-qa32\bench\results', [switch]$Hidden, [switch]$Old)
$sock = 'qa32i'
# Los repos /tmp/qa32i/p1..p6 se crean antes con /tmp/qa32/mki.sh (git init + PROJECT-STATE.md + cambios), no desde PowerShell (comillas).
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
  if (-not $Old) { $env:AGM_HELPER_BIN = '/tmp/qa32/agm-helper' }
  $env:AGM_TEST_SCRIPT = 'activate:1,activate:2,activate:3,activate:4,activate:5,activate:0'; $env:AGM_TEST_STEP_MS = '3000'
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/qa32i/p$_`",`"origin`":`"/tmp/qa32i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"claude`"}" }) -join ','
  $th = if ($Hidden) { 'true' } else { 'false' }
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":$th}" -Encoding ASCII
  & $Idle -Exe $Exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds 50 -OutDir $Out -Notes "QA 32: 6 claude en repos con agf, arboles visitados, $Minutes min, run $r ($Tag)"
  $log = "$Root\local\agm\logs\agm.log"
  Get-Content $log | Select-String "stats renders" | Select-Object -Last 3 | ForEach-Object { "run $r : $($_.Line)" }
  "run $r : lineas git: $((Select-String -Path $log -Pattern '\] git:' | Measure-Object).Count)  agf: $((Select-String -Path $log -Pattern '\] agf:' | Measure-Object).Count)"
  $n = (wsl.exe -d Ubuntu -- tmux -L $sock list-sessions 2>$null | Measure-Object -Line).Lines
  "run $r : sesiones tmux vivas = $n"
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS, Env:AGM_HELPER_BIN, Env:AGM_STATS -ErrorAction SilentlyContinue
  Start-Sleep 3
}
