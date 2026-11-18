#!/usr/bin/env bash
# Sincroniza spike/ al disco de Windows para compilar con cargo.exe/pnpm sin rutas UNC.
# Uso: spike/sync-win.sh [subcarpeta]   → imprime la ruta Windows destino.
set -euo pipefail
SRC="$(cd "$(dirname "$0")" && pwd)"
DST="/mnt/c/Users/angel/dev/gm-spike"
mkdir -p "$DST"
rsync -a --delete --exclude target --exclude node_modules --exclude 'src-tauri/target' \
  --exclude 'bench/results' --exclude fixtures "$SRC/${1:-}" "$DST/${1:+$(dirname "$1")/}"
# los resultados viajan de vuelta Windows → WSL
mkdir -p "$DST/bench/results"; rsync -a "$DST/bench/results/" "$SRC/bench/results/"
wslpath -w "$DST/${1:-}"
