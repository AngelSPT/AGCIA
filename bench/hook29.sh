#!/usr/bin/env bash
# Story 29: envia UN hook de prueba por el cliente `agm-helper hook` al socket de un helper AISLADO (XDG_RUNTIME_DIR propio).
# Uso: hook29.sh <xdg> <Evento> <fixture> <session_id> <cwd> [filtro jq]
# Nunca toca el hook.sock real del usuario: exige que <xdg> no sea /run/user/*.
set -euo pipefail
xdg=$1; ev=$2; fx=$3; sid=$4; cwd=$5; filt=${6:-.}
case "$xdg" in /run/user/*) echo "ABORTA: XDG de usuario real" >&2; exit 2;; esac
here="$(cd "$(dirname "$0")/.." && pwd)"
bin="${AGM_HOOK_BIN:-/tmp/dev29/agm-helper}"
jq --arg s "$sid" --arg c "$cwd" ".session_id=\$s | .cwd=\$c" "$here/crates/agm-core/tests/fixtures/hooks/$fx.json" | jq "$filt" \
  | XDG_RUNTIME_DIR="$xdg" "$bin" hook "$ev"
