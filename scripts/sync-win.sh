#!/usr/bin/env bash
# Sincroniza el repo (workspace Cargo) al disco de Windows para compilar con cargo.exe sin rutas UNC.
# Uso: scripts/sync-win.sh [subcarpeta]   -> imprime la ruta Windows destino.
# Destino: C:\Users\angel\dev\agm (fuera de gm-spike). Trae de vuelta bench/results.
set -euo pipefail
SRC="$(cd "$(dirname "$0")/.." && pwd)"
DST="${AGM_WIN_DST:-/mnt/c/Users/angel/dev/agm}"
mkdir -p "$DST/bench/results"
rsync -a --delete --exclude target --exclude node_modules --exclude .git --exclude spike \
  --exclude docs --exclude _bmad --exclude _bmad-output --exclude 'bench/results' \
  "$SRC/${1:-}" "$DST/${1:+$(dirname "$1")/}"
rsync -a "$DST/bench/results/" "$SRC/bench/results/"
wslpath -w "$DST/${1:-}"
