#!/usr/bin/env bash
# Story 39: lado WSL de bench/cap39.ps1. Alimenta con hooks de prueba el helper AISLADO /tmp/dev39cap/agm-helper.real (nunca el hook.sock real)
# para que el Panel muestre tarjetas de los proyectos qa (insignia larga) y corto.  Uso: cap39.sh feed
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
R=/tmp/dev39cap
REAL=$R/agm-helper.real
xdg() { for i in $(seq 1 60); do for p in $(pgrep -f "^$REAL --stdio" || true); do
    x=$(tr '\0' '\n' < /proc/$p/environ 2>/dev/null | sed -n 's/^XDG_RUNTIME_DIR=//p')
    case "$x" in /tmp/agm-iso-*) [ -S "$x/agm/hook.sock" ] && { echo "$x"; return 0; };; esac
  done; sleep 0.5; done; return 1; }
hook() { # <Evento> <fixture> <sid> <cwd>
  local x; x=$(xdg) || { echo "sin helper aislado" >&2; return 1; }
  case "$x" in /run/user/*) echo "ABORTA: XDG real" >&2; return 2;; esac
  jq --arg s "$3" --arg c "$4" '.session_id=$s | .cwd=$c' "$HERE/crates/agm-core/tests/fixtures/hooks/$2.json" | XDG_RUNTIME_DIR="$x" "$REAL" hook "$1"
}
case "${1:-}" in
feed)
  hook SessionStart SessionStart cap-a $R/qa >/dev/null
  hook UserPromptSubmit UserPromptSubmit cap-a $R/qa >/dev/null
  hook SessionStart SessionStart cap-b $R/corto >/dev/null
  hook Stop Stop cap-b $R/corto >/dev/null
  echo fed ;;
*) echo "uso: $0 feed" >&2; exit 1 ;;
esac
