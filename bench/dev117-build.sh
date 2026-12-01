#!/usr/bin/env bash
# Story 117 (cierre v1.7): compila en Windows las variantes que se miden, UNA copia de compilacion (CLAUDE.md: limpieza).
#   dev117-build.sh v17 <nombre> [features]   copia el worktree actual (sync-win; hay que haber ejecutado embed-helper.sh) y
#                                             compila agcia.exe release; lo deja en %TEMP%\agm-d117-<nombre>\agcia.exe
#   dev117-build.sh v16 <nombre> [features]   idem con el merge de la 97 (v1.6; `git archive` de $V16_REV)
#   dev117-build.sh ex                        ejemplos: s117_cierre (agm-core) y md_demo (agm-ui, test-hooks) -> %TEMP%\agm-d117-ex
#   dev117-build.sh clean                     borra la copia de Windows (con target\) y los temporales %TEMP%\agm-d117-*
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
export AGM_WIN_DST="${AGM_WIN_DST:-/mnt/c/Users/angel/dev/agm-dev117}"
V16_REV="${V16_REV:-2408d66}"
WINCARGO=/mnt/c/Users/angel/.cargo/bin/cargo.exe
TMPW=/mnt/c/Users/angel/AppData/Local/Temp
cmd="$1"; shift || true
winpath() { wslpath -w "$AGM_WIN_DST"; }
cargo_win() { local w; w="$(winpath)"; ( cd /mnt/c && "$WINCARGO" "$@" --manifest-path "${w}\\Cargo.toml" 2>&1 ); }
case "$cmd" in
  v17)
    name="$1"; feat="${2:-}"
    "$REPO/scripts/sync-win.sh" >/dev/null
    find "$AGM_WIN_DST" -path "$AGM_WIN_DST/target" -prune -o -type f -exec touch {} +   # fechas: ver v16
    args=(build --release -p agm-app); [ -n "$feat" ] && args+=(--features "$feat")
    cargo_win "${args[@]}" | tail -4
    mkdir -p "$TMPW/agm-d117-$name"; cp "$AGM_WIN_DST/target/release/agcia.exe" "$TMPW/agm-d117-$name/agcia.exe"
    ls -l "$TMPW/agm-d117-$name/agcia.exe"
    ;;
  v16)
    name="$1"; feat="${2:-}"
    src="$(mktemp -d)"
    git -C "$REPO" archive "$V16_REV" | tar -x -C "$src"
    mkdir -p "$AGM_WIN_DST/vendor/conpty"
    rsync -a --delete --exclude target --exclude 'vendor/conpty/*.exe' --exclude 'vendor/conpty/*.dll' --exclude 'bench/results' \
      --exclude docs --exclude _bmad --exclude _bmad-output --exclude .claude "$src/" "$AGM_WIN_DST/"
    cp -u "$REPO"/vendor/conpty/*.dll "$REPO"/vendor/conpty/*.exe "$AGM_WIN_DST/vendor/conpty/" 2>/dev/null || \
      cp -u /home/angel/PROYECTOS/gestor-multiproyecto/vendor/conpty/*.dll /home/angel/PROYECTOS/gestor-multiproyecto/vendor/conpty/*.exe "$AGM_WIN_DST/vendor/conpty/"
    rm -rf "$src"
    # rsync -a conserva las fechas del commit (anteriores a las de target\): sin esto cargo da por frescos los crates de la versión anterior
    find "$AGM_WIN_DST" -path "$AGM_WIN_DST/target" -prune -o -type f -exec touch {} +
    args=(build --release -p agm-app); [ -n "$feat" ] && args+=(--features "$feat")
    cargo_win "${args[@]}" | tail -4
    mkdir -p "$TMPW/agm-d117-$name"; cp "$AGM_WIN_DST/target/release/agcia.exe" "$TMPW/agm-d117-$name/agcia.exe"
    ls -l "$TMPW/agm-d117-$name/agcia.exe"
    ;;
  ex)
    "$REPO/scripts/sync-win.sh" >/dev/null
    find "$AGM_WIN_DST" -path "$AGM_WIN_DST/target" -prune -o -type f -exec touch {} +   # fechas: ver v16
    # agm-core solo no compila en Windows (falta la feature de registro que activa agm-ui): se compilan juntos
    cargo_win build --release -p agm-core -p agm-ui --example s117_cierre --example md_demo --features agm-ui/test-hooks | tail -4
    mkdir -p "$TMPW/agm-d117-ex"
    cp "$AGM_WIN_DST/target/release/examples/s117_cierre.exe" "$AGM_WIN_DST/target/release/examples/md_demo.exe" "$TMPW/agm-d117-ex/"
    ls -l "$TMPW/agm-d117-ex"
    ;;
  clean)
    rm -rf "$AGM_WIN_DST" "$TMPW"/agm-d117-* "$TMPW"/agm-d117*
    echo limpio
    ;;
esac
