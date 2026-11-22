#!/usr/bin/env bash
# Verificación story 01: build del workspace en Windows, build WSL de helper+proto,
# núcleo sin gpui y licencias. Uso: scripts/check.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
WINCARGO=/mnt/c/Users/angel/.cargo/bin/cargo.exe

echo "== sync a Windows =="
WIN=$("$HERE/sync-win.sh")
echo "$WIN"

echo "== cargo.exe build --workspace --exclude agm-helper (Windows; el helper es solo Linux) =="
( cd /mnt/c && "$WINCARGO" build --workspace --exclude agm-helper --manifest-path "${WIN}\\Cargo.toml" 2>&1 )

echo "== cargo build -p agm-helper -p agm-proto (WSL) =="
( cd "$HERE/.." && cargo build -p agm-helper -p agm-proto )

echo "== cargo test (WSL): helper, proto, tree y agm-core con los tests de helper real (--include-ignored) =="
# Los tests que necesitan target/debug/agm-helper están #[ignore]: en `cargo test` normal salen como "ignored";
# aquí el helper ya está compilado (paso anterior) y se ejecutan de verdad.
( cd "$HERE/.." && cargo test -p agm-helper -p agm-proto -p agm-tree && cargo test -p agm-core --lib -- --include-ignored && cargo test -p agm-core --test dead_pane --test qa24_respawn && cargo test -p agm-core --test panel_driver -- --include-ignored )

echo "== agm-theme: contraste (NFR-8), literales (NFR-9, BLOQUEANTE desde la story 23) y sin dependencias =="
( cd "$HERE/.." && cargo test -p agm-theme )
t=$( cd "$HERE/.." && cargo tree -p agm-theme --prefix none | grep -vc '^agm-theme ' || true )
echo "dependencias de agm-theme: $t"
[ "$t" = 0 ]

echo "== agm-core sin gpui =="
n=$( cd "$HERE/.." && cargo tree -p agm-core | grep -c gpui || true )
echo "apariciones de gpui: $n"
[ "$n" = 0 ]

echo "== cargo deny check (licencias + avisos) =="
( cd "$HERE/.." && cargo deny check )
echo "OK"
