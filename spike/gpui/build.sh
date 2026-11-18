#!/usr/bin/env bash
# Sincroniza y compila spike-gpui en Windows; copia el par conpty.dll + OpenConsole.exe junto al exe.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
WIN=$("$HERE/../sync-win.sh" gpui)
cd /mnt/c
/mnt/c/Users/angel/.cargo/bin/cargo.exe build --release --manifest-path "${WIN}\\Cargo.toml" "$@" 2>&1
mkdir -p /mnt/c/Users/angel/dev/gm-spike/gpui/target/release
cp "$HERE/vendor/conpty/conpty.dll" "$HERE/vendor/conpty/OpenConsole.exe" /mnt/c/Users/angel/dev/gm-spike/gpui/target/release/
