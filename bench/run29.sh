#!/usr/bin/env bash
# Story 29: funciones para lanzar agcia (build test-hooks, helper AISLADO) y generar los estados del panel con hooks de prueba.
# Uso: bench/run29.sh start29 'open:/tmp/dev29/odoo-erp,panel' [K=V|K=V] [cwd] ; bench/run29.sh all29 ; bench/run29.sh shot29 nombre ; bench/run29.sh stop29
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUN='C:\Users\angel\dev\dev29-run\agcia.exe'
PS="powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\\Users\\angel\\dev\\agm-dev29\\bench\\dev29.ps1"
OUT="$HERE/docs/qa/capturas-29"
H="$HERE/bench/hook29.sh"
start29() { $PS -Cmd start -A "$RUN|$1|${3:-/tmp/dev29/agcia}" -Env "${2:-}" | tail -1; }
stop29() { $PS -Cmd stop | tail -1; }
info29() { $PS -Cmd info -A "${1:-30}"; }
# XDG_RUNTIME_DIR aislado del helper lanzado por la app (el hijo `agm-helper --stdio` de /tmp/dev29/agm-helper cuyo entorno NO es /run/user)
xdg29() {
  for i in $(seq 1 40); do
    for p in $(pgrep -f '/tmp/dev29/agm-helper --stdio'); do
      x=$(tr '\0' '\n' < /proc/$p/environ 2>/dev/null | sed -n 's/^XDG_RUNTIME_DIR=//p')
      case "$x" in /tmp/agm-iso-*) [ -S "$x/agm/hook.sock" ] && { echo "$x"; return 0; };; esac
    done
    sleep 0.5
  done
  return 1
}
hk() { "$H" "$XDG" "$@"; }
# todos los estados: trabajando, permiso, espera, terminado, error, externo
all29() {
  XDG=$(xdg29) || { echo "sin helper aislado" >&2; return 1; }
  hk UserPromptSubmit UserPromptSubmit sess-agcia-0 /tmp/dev29/agcia
  hk UserPromptSubmit UserPromptSubmit sess-agcia-2 /tmp/dev29/agcia
  hk StopFailure StopFailure sess-agcia-2 /tmp/dev29/agcia
  hk UserPromptSubmit UserPromptSubmit sess-odoo-1 /tmp/dev29/odoo-erp
  hk UserPromptSubmit UserPromptSubmit sess-odoo-0 /tmp/dev29/odoo-erp
  timeout 3 "$H" "$XDG" PermissionRequest PermissionRequest.bash sess-odoo-0 /tmp/dev29/odoo-erp '.tool_input.command="python -m pytest tests/test_ventas.py -q"' || true
  hk Stop Stop sess-portal-0 /tmp/dev29/portal-web
  hk UserPromptSubmit UserPromptSubmit sess-portal-1 /tmp/dev29/portal-web
  hk Notification Notification.idle sess-portal-1 /tmp/dev29/portal-web '.notification_type="elicitation_dialog"'
  hk UserPromptSubmit UserPromptSubmit sess-ext-0 /tmp/dev29/otro
}
shot29() { $PS -Cmd shot -A "C:\\Users\\angel\\dev\\dev29-run\\$1.png" | tail -1; cp "/mnt/c/Users/angel/dev/dev29-run/$1.png" "$OUT/$1.png"; }

[ $# -gt 0 ] && "$@"
