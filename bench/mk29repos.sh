#!/usr/bin/env bash
# Story 29: proyectos de prueba en /tmp/dev29 (3 proyectos con git y PROJECT-STATE.md, y una carpeta «externa»).
set -e
rm -rf /tmp/dev29; mkdir -p /tmp/dev29/otro
mk() { # <nombre> <rama> <fase> <feature> [sin_estado]
  mkdir -p "/tmp/dev29/$1/src"; cd "/tmp/dev29/$1"
  git init -q -b "$2" .; git config user.email d@d; git config user.name d
  printf 'fn main() {}\n' > src/main.rs
  if [ -z "$5" ]; then
    printf '# Estado\n\n**Feature activa:** %s\n**Fase:** %s\n\n| # | Story | Estado |\n|---|---|---|\n| 1 | uno | completada |\n| 2 | dos | en progreso |\n' "$4" "$3" > PROJECT-STATE.md
  fi
  git add -A; git commit -q -m init
}
mk agcia master implementacion "story 21"
mk odoo-erp develop qa "story 08"
mk portal-web main x x sin
cp "$(dirname "$0")/../target/debug/agm-helper" /tmp/dev29/agm-helper 2>/dev/null || true
ls /tmp/dev29
