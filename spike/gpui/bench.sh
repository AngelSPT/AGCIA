#!/usr/bin/env bash
# Ejecuta los benchmarks de spike-gpui (rutas a y b). Requiere ./build.sh previo y /tmp/agm100m.txt en WSL.
# uso: spike/gpui/bench.sh [startup|latency|throughput|all] [a|b|ab]
set -uo pipefail
WHAT=${1:-all}; ROUTES=${2:-ab}
EXE='C:\Users\angel\dev\gm-spike\gpui\target\release\spike-gpui.exe'
RES=/mnt/c/Users/angel/dev/gm-spike/bench/results
[ -f /tmp/agm100m.txt ] || base64 /dev/urandom | head -c 104857600 > /tmp/agm100m.txt
run() { # args app...
  wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>/dev/null
  sleep 1
  powershell.exe -NoProfile -Command "Start-Process -FilePath '$EXE' -ArgumentList '$*'" || true
  sleep 3
  # espera a que el proceso termine (el propio exe tiene un vigilante de 420 s)
  for _ in $(seq 1 450); do
    n=$(powershell.exe -NoProfile -Command "@(Get-Process spike-gpui -ErrorAction SilentlyContinue).Count" | tr -d '\r')
    [ "$n" = "0" ] && break
    sleep 1
  done
  powershell.exe -NoProfile -Command "Get-Process spike-gpui -ErrorAction SilentlyContinue | Stop-Process -Force" 2>/dev/null
  wsl.exe -d Ubuntu -- pkill -x agm-helper 2>/dev/null
  sleep 1
}
for r in $(echo "$ROUTES" | sed 's/./& /g'); do
  if [[ $WHAT == startup1 ]]; then
    rm -f $RES/gpui-$r-startup-1term.json
    for i in $(seq 1 10); do
      ap=""; [ $i -gt 1 ] && ap="--append"
      run --route $r --terminals 1 --cmd bash --bench startup --no-tree --variant 1term $ap
    done
  fi
  if [[ $WHAT == startup || $WHAT == all ]]; then
    rm -f $RES/gpui-$r-startup.json $RES/gpui-$r-tree.json $RES/gpui-$r-startup-claude.json $RES/gpui-$r-startup-1term.json
    for i in $(seq 1 10); do
      ap=""; [ $i -gt 1 ] && ap="--append"
      run --route $r --terminals 6 --cmd bash --bench startup $ap
    done
    for i in $(seq 1 10); do
      ap=""; [ $i -gt 1 ] && ap="--append"
      run --route $r --terminals 6 --cmd claude --bench startup $ap
    done
    rm -f $RES/gpui-$r-startup-1term.json
    for i in $(seq 1 10); do
      ap=""; [ $i -gt 1 ] && ap="--append"
      run --route $r --terminals 1 --cmd bash --bench startup --no-tree --variant 1term $ap
    done
  fi
  if [[ $WHAT == latency || $WHAT == all ]]; then
    run --route $r --terminals 6 --cmd bash --no-tmux --bench latency --no-tree
    run --route $r --terminals 6 --cmd bash --bench latency --no-tree
    run --route $r --terminals 6 --cmd claude --bench latency --no-tree
  fi
  if [[ $WHAT == throughput || $WHAT == all ]]; then
    run --route $r --terminals 1 --cmd bash --no-tmux --bench throughput --no-tree
    run --route $r --terminals 1 --cmd bash --bench throughput --no-tree
  fi
done
wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>/dev/null
echo FIN
