#!/usr/bin/env bash
# Story 97 (FR-72 AC2): arbol de 50 000 entradas en WSL (100 carpetas x 499 archivos + las 100 carpetas, raiz aparte).
set -e
R="${1:-/tmp/agm-d97-tree50k}"
rm -rf "$R"; mkdir -p "$R" /tmp/agm-d97-xdg
for i in $(seq -w 0 99); do mkdir "$R/d$i"; (cd "$R/d$i" && seq 1 499 | sed 's/^/f/' | xargs touch); done
find "$R" -mindepth 1 | wc -l
