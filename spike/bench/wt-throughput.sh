#!/usr/bin/env bash
# Corre dentro de un panel de Windows Terminal (o en tmux dentro de WT). Uso: wt-throughput.sh <etiqueta> <marcador-windows>
# Mide con `date +%s%N` dentro de bash el tiempo de cat 100 MB y seq 1 5000000 (10 repeticiones cada uno).
f=/tmp/agm-100mb.txt
[ -f "$f" ] || yes "Lorem ipsum dolor sit amet, consectetur adipiscing elit 0123456789" | head -c 104857600 > "$f"
out=/tmp/wt-tp-$1.txt; : > "$out"
sleep 1
for k in cat seq; do
  for i in 1 2 3 4 5 6 7 8 9 10; do
    s=$(date +%s%N)
    if [ "$k" = cat ]; then cat "$f"; else seq 1 5000000; fi
    e=$(date +%s%N)
    echo "$k $(( (e - s) / 1000000 ))" >> "$out"
  done
done
clear; echo listo
touch "$2"
sleep 5
