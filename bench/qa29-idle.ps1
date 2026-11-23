<#
 qa29-idle.ps1 - QA 29: NFR-6 con 6 `claude` REALES en reposo y la pestana «Panel» visible. Mide, en la misma ventana de 5 min:
   - CPU del arbol de la app en Windows (idle.ps1: % de un nucleo, wakeups/renders por AGM_STATS en el log);
   - CPU en WSL por categoria (helper = incluye los `claude agents` hijos esperados, tmux, los 6 claude) con /tmp/qa29/wslcpu.py (2 lecturas de /proc, sin sondeo);
   - ejecuciones de `claude agents` (envoltura /tmp/qa29/bin/claude que anota cada una en /tmp/qa29/agents-calls.log).
 -Mode app: la app con estado propio; -Mode base: los mismos 6 claude con tmux y SIN app (control).
 Aislamiento: estado/LOCALAPPDATA propios (C:\Users\angel\dev\qa29-idle), tmux -L qa29i, helper AISLADO (AGM_HELPER_BIN = envoltura de QA),
 CLAUDE_CONFIG_DIR=/tmp/qa29cfg (config temporal; nunca ~/.claude*).
   .\qa29-idle.ps1 -Runs 3 -Mode app -Tag qa29-app
#>
param([int]$Runs = 3, [ValidateSet('app', 'base')][string]$Mode = 'app', [string]$Tag = 'qa29-app', [int]$Minutes = 5,
  [string]$Exe = 'C:\Users\angel\dev\qa29-run\agcia.exe', [string]$Root = 'C:\Users\angel\dev\qa29-idle',
  [string]$Idle = 'C:\Users\angel\dev\agm-qa29\bench\idle.ps1', [string]$Out = 'C:\Users\angel\dev\agm-qa29\bench\results', [int]$Settle = 60, [string]$Script = 'panel', [switch]$Work)
$sock = 'qa29i'
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  wsl.exe -d Ubuntu -- rm -f /tmp/qa29/agents-calls.log
  $secs = $Minutes * 60
  "run $r carga host al inicio: $((Get-CimInstance Win32_Processor).LoadPercentage) %  (procesos agm-dev36/cargo: $((Get-Process cargo,rustc -ErrorAction SilentlyContinue | Measure-Object).Count))"
  # medidas de WSL en segundo plano: esperan lo mismo que idle.ps1 (Settle) y miden $secs
  $w = Start-Process -FilePath wsl.exe -ArgumentList @('-d', 'Ubuntu', '--', 'python3', '/tmp/qa29/wslcpu.py', "$Settle", "$secs", "$Tag-run$r") -RedirectStandardOutput "$Root-wsl-$Tag-$r.json" -PassThru -WindowStyle Hidden
  if ($Mode -eq 'app') {
    $pr = Start-Process -FilePath wsl.exe -ArgumentList @('-d','Ubuntu','--','bash','/tmp/qa29/prompts.sh','25') -PassThru -WindowStyle Hidden
    if ($Work) { $wk = Start-Process -FilePath wsl.exe -ArgumentList @('-d','Ubuntu','--','bash','-c','sleep 40; python3 /tmp/qa29/work.py qa29i idle1-0 345') -PassThru -WindowStyle Hidden }
    Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
    $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
    $env:AGM_HELPER_BIN = '/tmp/qa29/helper-wrap.sh'; $env:CLAUDE_CONFIG_DIR = '/tmp/qa29cfg'; $env:WSLENV = 'CLAUDE_CONFIG_DIR'
    if ($Script -and $Script -ne 'none') { $env:AGM_TEST_SCRIPT = $Script; $env:AGM_TEST_STEP_MS = '3000' }
    $tabs = (1..6 | ForEach-Object { "{`"project`":`"idle$_`",`"cwd`":`"/tmp/qa29/idle$_`",`"origin`":`"/tmp/qa29/idle$_`",`"session`":`"idle$_-0`",`"cmd`":`"claude --model haiku --permission-mode default`"}" }) -join ','
    Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":false}" -Encoding ASCII
    & $Idle -Exe $Exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds $Settle -OutDir $Out -Notes "QA 29: 6 claude reales (haiku, config temporal), pestana Panel, $Minutes min, run $r ($Tag)"
    $log = "$Root\local\agm\logs\agm.log"
    Get-Content $log | Select-String 'stats|panel:' | Select-Object -Last 6 | ForEach-Object { "run $r : $($_.Line)" }
    Copy-Item $log "$Out\$Tag-run$r.agm.log" -Force
  } else {
    $pr = Start-Process -FilePath wsl.exe -ArgumentList @('-d','Ubuntu','--','bash','/tmp/qa29/prompts.sh','25') -PassThru -WindowStyle Hidden
    foreach ($i in 1..6) { wsl.exe -d Ubuntu -- env -i HOME=/home/angel PATH=/home/angel/.local/bin:/usr/bin:/bin TERM=xterm-256color LANG=C.UTF-8 CLAUDE_CONFIG_DIR=/tmp/qa29cfg tmux -L $sock new-session -d -s "idle$i-0" -c "/tmp/qa29/idle$i" -x 150 -y 45 "claude --model haiku" }
    Start-Sleep -Seconds ($Settle + $secs + 2)
  }
  "run $r carga host al final: $((Get-CimInstance Win32_Processor).LoadPercentage) %"
  $w.WaitForExit(30000) | Out-Null
  "run $r wsl: " + (Get-Content "$Root-wsl-$Tag-$r.json" -Raw)
  "run $r agents-calls: " + ((wsl.exe -d Ubuntu -- cat /tmp/qa29/agents-calls.log 2>$null | Measure-Object -Line).Lines)
  wsl.exe -d Ubuntu -- cp /tmp/qa29/agents-calls.log "/tmp/qa29/agents-calls-$Tag-$r.log" 2>$null
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS, Env:AGM_HELPER_BIN, Env:AGM_STATS, Env:CLAUDE_CONFIG_DIR, Env:WSLENV -ErrorAction SilentlyContinue
  Start-Sleep 3
}
