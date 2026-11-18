#!/usr/bin/env bash
# Sincroniza y compila en Windows: frontend (vite) + binario release. Uso desde WSL: spike/tauri/build-win.sh
set -euo pipefail
cd "$(dirname "$0")/.."; ./sync-win.sh tauri >/dev/null; cd /mnt/c
cmd.exe /c 'cd /d C:\Users\angel\dev\gm-spike\tauri && pnpm install && pnpm exec vite build && cd src-tauri && C:\Users\angel\.cargo\bin\cargo.exe build --release --offline' 2>&1 | tail -${TAILN:-8}
