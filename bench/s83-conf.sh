#!/usr/bin/env bash
# s83-conf.sh - Story 83: coste del `if-shell` de tmux/agm.conf (OSC 8, story 82) en el ARRANQUE de un servidor tmux NUEVO.
# Compara el agm.conf completo con el mismo sin el bloque `if-shell`, alternando, N repeticiones. Solo socket propio (-L agm-d83-c).
#   bash bench/s83-conf.sh [N]
set -u
N="${1:-30}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
S=agm-d83-c
T=/tmp/agm-d83-conf
mkdir -p "$T"
cp "$HERE/tmux/agm.conf" "$T/con.conf"
grep -v '^if-shell' "$T/con.conf" > "$T/sin.conf"
tmux -V
echo "lineas if-shell en con.conf: $(grep -c '^if-shell' "$T/con.conf"); en sin.conf: $(grep -c '^if-shell' "$T/sin.conf")"
one() { # one <conf>: ms hasta que el servidor responde tras `new-session -d` con ese conf
  local a b
  a=$(date +%s%N)
  tmux -L "$S" -f "$1" new-session -d -s t 'sleep 30'
  b=$(date +%s%N)
  tmux -L "$S" kill-server 2>/dev/null
  echo $(( (b - a) / 1000 ))
}
one "$T/con.conf" >/dev/null; one "$T/sin.conf" >/dev/null   # calentar
con=(); sin=()
for i in $(seq 1 "$N"); do con+=("$(one "$T/con.conf")"); sin+=("$(one "$T/sin.conf")"); done
stat() { printf '%s\n' "$@" | python3 -c 'import sys,statistics as st; v=sorted(int(x) for x in sys.stdin.read().split()); print("n=%d media=%.0f us p50=%.0f us p95=%d us min=%d max=%d" % (len(v), st.mean(v), st.median(v), v[min(len(v)-1,int(len(v)*0.95))], v[0], v[-1]))'; }
echo -n "con if-shell: "; stat "${con[@]}"
echo -n "sin if-shell: "; stat "${sin[@]}"
tmux -L "$S" -f "$T/con.conf" new-session -d -s t 'sleep 5'
echo "terminal-features con el bloque: $(tmux -L "$S" show -s terminal-features | tr '\n' ' ')"
tmux -L "$S" kill-server 2>/dev/null
rm -rf "$T"
