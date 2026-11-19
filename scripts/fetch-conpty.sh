#!/usr/bin/env bash
# Descarga conpty.dll + OpenConsole.exe (NuGet Microsoft.Windows.Console.ConPTY, MIT) a vendor/conpty/ (S12: no se versionan).
# La versión sale del .nuspec versionado. Uso: scripts/fetch-conpty.sh [--force]
set -euo pipefail
DIR="$(cd "$(dirname "$0")/../vendor/conpty" && pwd)"
if [ "${1:-}" != "--force" ] && [ -f "$DIR/conpty.dll" ] && [ -f "$DIR/OpenConsole.exe" ]; then
  echo "ya presentes en $DIR"; exit 0
fi
VER="$(sed -n 's:.*<version>\(.*\)</version>.*:\1:p' "$DIR/Microsoft.Windows.Console.ConPTY.nuspec" | tr -d '\r' | head -1)"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
echo "descargando Microsoft.Windows.Console.ConPTY $VER"
curl -fsSL -o "$TMP/p.zip" "https://www.nuget.org/api/v2/package/Microsoft.Windows.Console.ConPTY/$VER"
python3 -I -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" "$TMP/p.zip" "$TMP/x"
cp "$TMP/x/runtimes/win-x64/native/conpty.dll" "$DIR/"
cp "$TMP/x/build/native/runtimes/x64/OpenConsole.exe" "$DIR/"
echo "OK -> $DIR"
