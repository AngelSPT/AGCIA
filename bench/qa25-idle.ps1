<# qa25-idle.ps1 - QA 23: NFR-6 (6 claude, N min) con vigilancia de las sesiones: cada 10 s anota paneles vivos/muertos (tmux remain-on-exit on
   para poder ver el motivo de una muerte). Socket qa25i, estado de prueba. #>
param([Parameter(Mandatory)][string]$Exe, [int]$Runs = 1, [int]$Minutes = 5, [string]$Tag = 'qa25-claude6', [string]$Root = 'C:\Users\angel\dev\qa25-idle',
  [string]$Idle = 'C:\Users\angel\dev\agm-qa25\bench\idle.ps1', [string]$Out = 'C:\Users\angel\dev\agm-qa25\bench\results')
$sock = 'qa25i'
wsl.exe -d Ubuntu -- bash -c 'mkdir -p /tmp/qa25i/p1 /tmp/qa25i/p2 /tmp/qa25i/p3 /tmp/qa25i/p4 /tmp/qa25i/p5 /tmp/qa25i/p6' | Out-Null
foreach ($r in 1..$Runs) {
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
  $tabs = (1..6 | ForEach-Object { "{`"project`":`"p$_`",`"cwd`":`"/tmp/qa25i/p$_`",`"origin`":`"/tmp/qa25i/p$_`",`"session`":`"p$_-0`",`"cmd`":`"claude`"}" }) -join ','
  Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[$tabs],`"active`":0,`"tree_hidden`":true}" -Encoding ASCII
  $watch = Start-Job -ArgumentList $sock, "$Root\watch-$r.log" -ScriptBlock {
    param($sock, $log)
    $t0 = Get-Date
    while (((Get-Date) - $t0).TotalMinutes -lt 12) {
      $l = (& wsl.exe -d Ubuntu -- bash -c "tmux -L $sock set-option -g remain-on-exit on 2>/dev/null; tmux -L $sock list-panes -a -F '#{session_name}:#{pane_dead}:#{pane_dead_status}:#{pane_current_command}' 2>&1 | tr '\n' ' '") -join ' '
      "{0:N0}s {1}" -f ((Get-Date) - $t0).TotalSeconds, $l | Add-Content $log
      Start-Sleep -Seconds 10
    }
  }
  & $Idle -Exe $Exe -Candidate agm -Route none -Variant "$Tag-run$r" -Minutes $Minutes -SettleSeconds 40 -OutDir $Out -Notes "QA 23: 6 claude, $Minutes min, run $r"
  Stop-Job $watch -ErrorAction SilentlyContinue; Remove-Job $watch -Force -ErrorAction SilentlyContinue
  $n = (wsl.exe -d Ubuntu -- tmux -L $sock list-sessions 2>$null | Measure-Object -Line).Lines
  "run $r : sesiones tmux vivas = $n"
  # motivo de las muertas (si remain-on-exit las conservó)
  wsl.exe -d Ubuntu -- bash -c "for s in p1-0 p2-0 p3-0 p4-0 p5-0 p6-0; do echo == `$s; tmux -L $sock capture-pane -p -t `$s 2>&1 | grep -v '^\s*`$' | tail -n 6; done" 2>&1 | Out-File "$Root\panes-$r.txt" -Encoding utf8
  wsl.exe -d Ubuntu -- tmux -L $sock kill-server 2>$null
  Start-Sleep 3
}
