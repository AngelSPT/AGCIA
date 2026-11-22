$Root='C:\Users\angel\dev\qa23-d2'; $sock='qa23i2'
wsl.exe -d Ubuntu -- bash -c 'tmux -L qa23i2 kill-server 2>/dev/null; mkdir -p /tmp/qa23i2/p1' | Out-Null
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA="$Root\local"; $env:AGM_STATE_DIR="$Root\state"
Set-Content "$Root\state\state.json" "{`"version`":3,`"socket`":`"$sock`",`"tabs`":[{`"project`":`"p1`",`"cwd`":`"/tmp/qa23i2/p1`",`"origin`":`"/tmp/qa23i2/p1`",`"session`":`"p1-0`",`"cmd`":`"claude`"}],`"active`":0,`"tree_hidden`":true}" -Encoding ASCII
$p = Start-Process 'C:\Users\angel\dev\qa23-run-new\agcia.exe' -PassThru
Start-Sleep 25
wsl.exe -d Ubuntu -- bash -c "tmux -L $sock list-panes -a -F '#{session_name} fg=#{pane_current_command}'; ps -o comm= --ppid `$(tmux -L $sock list-panes -a -F '#{pane_pid}')" 2>&1 | Select-String -NotMatch bogus
Stop-Process -Id $p.Id -Force; wsl.exe -d Ubuntu -- tmux -L $sock kill-server
