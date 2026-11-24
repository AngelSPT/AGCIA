#!/usr/bin/env bash
# Story 45: e2e de la bandeja con el cliente `agm-helper hook` REAL contra el helper AISLADO de la app (nunca el hook.sock real).
# Uso: bench/run30.sh perm <allow|deny> <cwd> ; imprime la salida stdout del hook (la decision que recibiria `claude`).
#  El paso `decide:allow|deny` del guion de la app (feature test-hooks) hace lo mismo que el clic en Permitir/Denegar.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${AGM_HOOK_BIN:-/tmp/dev45b/agm-helper}"
xdg30() {
  for i in $(seq 1 40); do
    for p in $(pgrep -f "$BIN --stdio"); do
      x=$(tr '\0' '\n' < /proc/$p/environ 2>/dev/null | sed -n 's/^XDG_RUNTIME_DIR=//p')
      case "$x" in /tmp/agm-iso-*) [ -S "$x/agm/hook.sock" ] && { echo "$x"; return 0; };; esac
    done
    sleep 0.5
  done
  return 1
}
perm() {
  local xdg; xdg=$(xdg30) || { echo "sin helper aislado" >&2; return 1; }
  case "$xdg" in /run/user/*) echo "ABORTA: XDG real" >&2; return 2;; esac
  local sid=${3:-sess-45-a} cwd=$2 fx=${4:-PermissionRequest.bash}
  local t0; t0=$(date +%s%3N)
  jq --arg s "$sid" --arg c "$cwd" '.session_id=$s | .cwd=$c' "$HERE/crates/agm-core/tests/fixtures/hooks/$fx.json" \
    | XDG_RUNTIME_DIR="$xdg" timeout 70 "$BIN" hook PermissionRequest
  echo "(salida del hook tras $(( $(date +%s%3N) - t0 )) ms; rc=$?)"
}
[ $# -gt 0 ] && "$@"
