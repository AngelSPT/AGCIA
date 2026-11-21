#!/usr/bin/env bash
# Compila agm-helper en WSL (release) y lo instala en ~/.local/bin (A5).
# Uso: scripts/install-helper.sh [nombre-destino]   (por defecto: agm-helper)
# Si ya existe un agm-helper que NO es de este repo (p. ej. el del spike), se guarda como <destino>.spike.bak.
set -euo pipefail
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cargo="${CARGO:-$HOME/.cargo/bin/cargo}"
name="${1:-agm-helper}"
dest="$HOME/.local/bin/$name"
cd "$repo"
"$cargo" build --release -p agm-helper
mkdir -p "$HOME/.local/bin"
if [ -f "$dest" ] && ! "$dest" --version >/dev/null 2>&1 && [ ! -e "$dest.spike.bak" ]; then
  cp -p "$dest" "$dest.spike.bak"
  echo "copia de seguridad: $dest.spike.bak"
fi
install -m 755 target/release/agm-helper "$dest.new" && mv -f "$dest.new" "$dest"
echo "instalado: $dest"
"$dest" --version
echo "hooks de Claude (opcional, edita ~/.claude/settings.json con copia settings.json.agm-bak):"
echo "  $dest install-hooks --helper $dest"
