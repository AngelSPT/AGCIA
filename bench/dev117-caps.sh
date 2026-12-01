#!/usr/bin/env bash
# Story 117 (copia de cap37.sh): lado WSL de las capturas (bench/cap37.ps1). Todo vive en /tmp/dev37 (se borra con `clean`); nunca toca el hook.sock real.
#   prep   -> proyectos de prueba (git + PROJECT-STATE.md de agf), repo de visor/árbol (mk25repo.sh), helper AISLADO (envoltura que fija HOME
#             falso con un `claude` de mentira, para que `claude agents` no liste las sesiones reales del usuario)
#   feed   -> envía hooks de prueba por el cliente `agm-helper hook` al helper aislado: Trabajando, Permiso (bandeja), Terminado, Espera, Error
#   clean  -> borra /tmp/dev37 y mata procesos de la prueba
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
R=/tmp/agm-d117cap
REAL=$R/agm-helper.real
xdg() { for i in $(seq 1 60); do for p in $(pgrep -f "$REAL --stdio" || true); do
    x=$(tr '\0' '\n' < /proc/$p/environ 2>/dev/null | sed -n 's/^XDG_RUNTIME_DIR=//p')
    case "$x" in /tmp/agm-iso-*) [ -S "$x/agm/hook.sock" ] && { echo "$x"; return 0; };; esac
  done; sleep 0.5; done; return 1; }
hook() { # <Evento> <fixture> <sid> <cwd>
  local x; x=$(xdg) || { echo "sin helper aislado" >&2; return 1; }
  case "$x" in /run/user/*) echo "ABORTA: XDG real" >&2; return 2;; esac
  jq --arg s "$3" --arg c "$4" '.session_id=$s | .cwd=$c' "$HERE/crates/agm-core/tests/fixtures/hooks/$2.json" | XDG_RUNTIME_DIR="$x" "$REAL" hook "$1"
}
mk() { # <nombre> <rama> <fase> <feature> [sin_estado]
  mkdir -p "$R/$1/src"
  ( cd "$R/$1"; git init -q -b "$2" .; git config user.email d@d; git config user.name d
    printf 'fn main() {}\n' > src/main.rs
    [ -n "${5:-}" ] || printf '# Estado\n\n**Feature activa:** %s\n**Fase:** %s\n\n| # | Story | Estado |\n|---|---|---|\n| 1 | uno | completada |\n| 2 | dos | en-progreso |\n' "$4" "$3" > PROJECT-STATE.md
    git add -A; git commit -q -m init )
}
case "${1:-}" in
prep)
  rm -rf $R; mkdir -p $R/home/.local/bin $R/otro $R/otro2 $R/vacio
  mk agcia master implementacion "v1 cierre"; mk odoo-erp develop qa "story 08"; mk portal-web main x x sin
  bash "$HERE/bench/mk25repo.sh" $R/viewer >/dev/null
  cp "${AGM_CAP_HELPER:-$HOME/.local/bin/agm-helper}" $REAL
  printf '#!/bin/bash\nif [ "$1" = agents ]; then echo "[]"; else echo "2.1.330"; fi\n' > $R/home/.local/bin/claude; chmod +x $R/home/.local/bin/claude
  printf '#!/bin/bash\nHOME=%s/home PATH=/usr/bin:/bin exec %s "$@"\n' $R $REAL > $R/agm-helper; chmod +x $R/agm-helper
  ls $R ;;
feed)
  # PermissionRequest espera la decisión (hasta ~55 s): en segundo plano y el último.
  hook SessionStart SessionStart cap-a $R/agcia >/dev/null
  hook UserPromptSubmit UserPromptSubmit cap-a $R/agcia >/dev/null
  hook PreToolUse PreToolUse.bash cap-a $R/agcia >/dev/null
  hook SessionStart SessionStart cap-c $R/portal-web >/dev/null
  hook Stop Stop cap-c $R/portal-web >/dev/null
  hook SessionStart SessionStart cap-d $R/otro >/dev/null
  hook Notification Notification cap-d $R/otro >/dev/null
  hook SessionStart SessionStart cap-e $R/otro2 >/dev/null
  hook StopFailure StopFailure cap-e $R/otro2 >/dev/null
  hook SessionStart SessionStart cap-b $R/odoo-erp >/dev/null
  ( hook PermissionRequest PermissionRequest.bash cap-b $R/odoo-erp >/dev/null 2>&1 & ) ; sleep 1; echo fed ;;
clean)
  pkill -f "$REAL" 2>/dev/null || true; rm -rf $R; echo limpio ;;
*) echo "uso: $0 prep|feed|clean" >&2; exit 1 ;;
esac
