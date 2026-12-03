#!/usr/bin/env bash
# Verificación completa del repo (story 01 + story 84). Uso: scripts/check.sh [--quick]
# Pasos: cargo fmt --check, clippy -D warnings (WSL y Windows), build Windows, build/tests WSL
# (helper, proto, tree, core, theme), tests de agm-ui y agm-app en la copia de Windows, sin gpui en
# agm-core, cargo deny y build release (en Windows; WSL no puede enlazar agm-app/agm-ui).
# --quick omite SOLO el build release (el modo completo no omite nada).
# Exclusiones documentadas: agm-app/agm-ui no se compilan en WSL (embed_resource/gpui de Windows) y
# el ejemplo `remote` solo hace algo en Windows (stub en Linux); por eso clippy/tests de esos crates corren con cargo.exe.
# Story 110: antes de sincronizar se ejecuta scripts/embed-helper.sh (helper musl/gnu embebido en el exe).
# Tiempo total: se imprime al final ("TIEMPO TOTAL"). Referencia (Dev, story 84): ver informe/PROJECT-STATE.
set -euo pipefail
T0=$SECONDS
QUICK=0
[ "${1:-}" = "--quick" ] && QUICK=1
HERE="$(cd "$(dirname "$0")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
WINCARGO=/mnt/c/Users/angel/.cargo/bin/cargo.exe

echo "== cargo fmt --all --check =="
( cd "$HERE/.." && cargo fmt --all --check )

echo "== helper embebido (story 110): scripts/embed-helper.sh =="
# `agm-app/build.rs` incrusta crates/agm-app/assets/helper/ y FALLA en release si falta (salvo AGM_ALLOW_NO_HELPER=1, que
# este script no fija). Se regenera siempre aquí para que el exe lleve el helper del árbol actual; sync-win lo copia a Windows.
"$HERE/embed-helper.sh"

echo "== sync a Windows =="
WIN=$("$HERE/sync-win.sh")
echo "$WIN"

echo "== cargo.exe clippy --workspace --all-targets -D warnings (Windows; el helper es solo Linux) =="
( cd /mnt/c && "$WINCARGO" clippy --workspace --exclude agm-helper --all-targets --manifest-path "${WIN}\\Cargo.toml" -- -D warnings 2>&1 )

echo "== cargo clippy (WSL): todos los crates salvo agm-app/agm-ui, -D warnings =="
( cd "$HERE/.." && cargo clippy --workspace --exclude agm-app --exclude agm-ui --all-targets -- -D warnings )

echo "== cargo.exe test -p agm-ui -p agm-app (Windows) =="
( cd /mnt/c && "$WINCARGO" test -p agm-ui -p agm-app --manifest-path "${WIN}\\Cargo.toml" 2>&1 )

echo "== cargo.exe build --workspace --exclude agm-helper (Windows; el helper es solo Linux) =="
( cd /mnt/c && "$WINCARGO" build --workspace --exclude agm-helper --manifest-path "${WIN}\\Cargo.toml" 2>&1 )

echo "== cargo build -p agm-helper -p agm-proto (WSL) =="
( cd "$HERE/.." && cargo build -p agm-helper -p agm-proto )

echo "== cargo test (WSL): helper, proto, tree y agm-core con los tests de helper real (--include-ignored) =="
# Los tests que necesitan target/debug/agm-helper están #[ignore]: en `cargo test` normal salen como "ignored";
# aquí el helper ya está compilado (paso anterior) y se ejecutan de verdad.
( cd "$HERE/.." && cargo test -p agm-helper -p agm-proto -p agm-tree && cargo test -p agm-core --lib -- --include-ignored && cargo test -p agm-core --test dead_pane --test qa24_respawn --test no_console_window --test editor_batch && cargo test -p agm-core --test panel_driver -- --include-ignored )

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
if [ "$QUICK" = 0 ]; then
  echo "== cargo.exe build --release (Windows) =="
  ( cd /mnt/c && "$WINCARGO" build --release --workspace --exclude agm-helper --manifest-path "${WIN}\\Cargo.toml" 2>&1 )
  echo "== cargo build --release -p agm-helper -p agm-proto (WSL) =="
  ( cd "$HERE/.." && cargo build --release -p agm-helper -p agm-proto )
fi
echo "OK"
echo "TIEMPO TOTAL: $((SECONDS - T0)) s"
