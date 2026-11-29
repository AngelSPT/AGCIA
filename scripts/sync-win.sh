#!/usr/bin/env bash
# Sincroniza el repo (workspace Cargo) al disco de Windows para compilar con cargo.exe sin rutas UNC.
# Uso: scripts/sync-win.sh [subcarpeta]   -> imprime la ruta Windows destino.
# Destino: C:\Users\angel\dev\agm (fuera de gm-spike). Trae de vuelta bench/results.
set -euo pipefail
SRC="$(cd "$(dirname "$0")/.." && pwd)"
DST="${AGM_WIN_DST:-/mnt/c/Users/angel/dev/agm}"
# Protección: desde un worktree hay que fijar AGM_WIN_DST (ruta WSL /mnt/c/...); si no, se pisaría la copia por defecto.
if [ -z "${AGM_WIN_DST:-}" ] && [ "$(git -C "$SRC" rev-parse --git-dir 2>/dev/null)" != "$(git -C "$SRC" rev-parse --git-common-dir 2>/dev/null)" ]; then
  echo "ERROR: ejecutado desde un worktree sin AGM_WIN_DST; fija AGM_WIN_DST=/mnt/c/Users/angel/dev/<propia>" >&2
  exit 2
fi
case "$DST" in /mnt/*) ;; *) echo "ERROR: AGM_WIN_DST debe ser una ruta WSL (/mnt/c/...): $DST" >&2; exit 2;; esac
mkdir -p "$DST/bench/results"
# .claude: worktrees de agentes (cientos de copias del repo) y skills; nunca deben viajar a Windows.
rsync -a --delete --exclude target --exclude node_modules --exclude .git --exclude .claude --exclude spike \
  --include docs/manual-usuario.md --exclude 'docs/*' --exclude _bmad --exclude _bmad-output --exclude 'bench/results' --exclude 'vendor/conpty/*.exe' --exclude 'vendor/conpty/*.dll' \
  "$SRC/${1:-}" "$DST/${1:+$(dirname "$1")/}"
# vendor/conpty/*.exe|dll no están versionados (.gitignore): se copian del checkout principal (o de SRC) para
# que la copia de Windows compile también desde un worktree. Sin ellos, avisa.
MAIN="$(cd "$SRC" && cd "$(git rev-parse --git-common-dir 2>/dev/null)/.." 2>/dev/null && pwd || echo "$SRC")"
mkdir -p "$DST/vendor/conpty"
for d in "$SRC" "$MAIN"; do
  if ls "$d"/vendor/conpty/*.dll "$d"/vendor/conpty/*.exe >/dev/null 2>&1; then
    cp -u "$d"/vendor/conpty/*.dll "$d"/vendor/conpty/*.exe "$DST/vendor/conpty/" 2>/dev/null || true
    break
  fi
done
ls "$DST"/vendor/conpty/*.dll >/dev/null 2>&1 || echo "AVISO: faltan vendor/conpty/*.dll (ver vendor/README.md)" >&2
rsync -a "$DST/bench/results/" "$SRC/bench/results/"
wslpath -w "$DST/${1:-}"
