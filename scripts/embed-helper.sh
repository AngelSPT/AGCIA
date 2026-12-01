#!/usr/bin/env bash
# Story 110 (FR-87, S281): compila agm-helper (release) en WSL y deja binario + sha256 + version en
# crates/agm-app/assets/helper/ (NO versionados: .gitignore). `agm-app/build.rs` los incrusta en el exe.
# Prefiere el target estático x86_64-unknown-linux-musl; si no está instalado, usa el gnu del host (R81).
# Uso: scripts/embed-helper.sh
set -euo pipefail
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
out="$repo/crates/agm-app/assets/helper"
cd "$repo"
target=x86_64-unknown-linux-gnu
if rustup target list --installed 2>/dev/null | grep -qx x86_64-unknown-linux-musl; then
  target=x86_64-unknown-linux-musl
fi
echo "target: $target"
cargo build --release -p agm-helper --target "$target"
bin="target/$target/release/agm-helper"
mkdir -p "$out"
install -m 755 "$bin" "$out/agm-helper"
# Sin símbolos de depuración: ~8 MB -> ~2 MB (R81: el exe no debe engordar sin necesidad).
strip --strip-all "$out/agm-helper" 2>/dev/null || true
( cd "$out" && sha256sum agm-helper | cut -d' ' -f1 > agm-helper.sha256 )
# `agm-helper --version` imprime «agm-helper X.Y.Z (proto N)»: solo se guarda X.Y.Z.
"$out/agm-helper" --version | awk '{print $2}' > "$out/agm-helper.version"
echo "embebido: $out/agm-helper ($(stat -c %s "$out/agm-helper") bytes, v$(cat "$out/agm-helper.version"), sha256 $(cut -c1-12 "$out/agm-helper.sha256"))"
