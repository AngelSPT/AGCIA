<# qa34-idle.ps1 - QA 34: NFR-6 (6 claude en reposo) con el visor abierto en SOLO LECTURA (-Mode viewer) o con el EDITOR abierto (-Mode editor).
   Estado propio (Root), socket qa34i, helper del worktree aislado (AGM_HELPER_BIN=/tmp/qa34/agm-helper). El archivo abierto lo abre el gancho
   AGM_TEST_SCRIPT (treeopen[,edit]) y despues no se toca nada. Requiere agcia.exe con --features test-hooks. #>
param([Parameter(Mandatory)][string]$Exe, [ValidateSet('viewer','editor')][string]$Mode = 'editor', [int]$Runs = 1, [int]$Minutes = 5, [string]$Tag = 'qa34',
  [string]$Root = 'C:\Users\angel\dev\qa34-idle', [string]$Idle = 'C:\Users\angel\dev\agm-qa34\bench\idle.ps1', [string]$Out = 'C:\Users\angel\dev\agm-qa34\bench\results')
$sock = 'qa34i'
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa34i/p1 /tmp/qa34i/p2 /tmp/qa34i/p3 /tmp/qa34i/p4 /tmp/qa34i/p5 /tmp/qa34i/p6; cp /tmp/qa34w/hola.rs /tmp/qa34i/p1/a.rs' | Out-Null
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/qa34/agm-helper'
  $env:AGM_TEST_SCRIPT = if ($Mode -eq 'editor') { 'treeopen:a.rs,edit' } else { 'treeopen:a.rs' }; $env:AGM_TEST_STEP_MS = '4000'
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/qa34i/p$_`",`"origin`":`"/tmp/qa34i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"claude`"}" }) -join ','
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0}" -Encoding ASCII
  & $Idle -Exe $Exe -Candidate agm -Route none -Variant "$Tag-$Mode-run$r" -Minutes $Minutes -SettleSeconds 45 -OutDir $Out -Notes "QA 34: 6 claude, $Mode, $Minutes min, run $r"
  $log = "$Root\local\agm\logs\agm.log"
  $ok = if (Test-Path $log) { (Select-String -Path $log -Pattern 'listo para editar|visor: .*listo para pintar' -SimpleMatch:$false | Measure-Object).Count } else { 0 }
  "run $r ($Mode): lineas de visor/editor abiertos en el log = $ok"
  if ($Mode -eq 'editor') { $e = (Select-String -Path $log -Pattern 'listo para editar' | Measure-Object).Count; "run ${r}: editor abierto = $e" }
  $n = (wsl.exe -d Ubuntu -- tmux -L $sock list-sessions 2>$null | Measure-Object -Line).Lines
  "run $r : sesiones tmux vivas = $n"
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS, Env:AGM_HELPER_BIN -ErrorAction SilentlyContinue
  Start-Sleep 3
}
