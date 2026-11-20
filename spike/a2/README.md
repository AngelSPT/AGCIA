# Spike A2 (story 18)
- `hook.sh <evento>`: registra stdin en `$SPIKE_DIR/out` y responde según `$SPIKE_DIR/mode-<evento>` (`none|allow|deny|ask|bad|extra|sleepN|delayN-allow|delayN-deny`).
- `settings.spike.json`: hooks de prueba (se cargan vía `CLAUDE_CONFIG_DIR=/tmp/spike18/home`, nunca `~/.claude/settings.json`).
- `start.sh`: `claude` interactivo en tmux socket `spike18`, cwd `/tmp/spike18/proj`, `--permission-mode default`.
- `case.sh`, `timing.sh`: lanzan un prompt que provoca un permiso y capturan la pantalla.
Preparación: `mkdir -p /tmp/spike18/{home,proj}`; copiar `settings.spike.json` a `/tmp/spike18/home/settings.json`; enlazar `~/.claude/.credentials.json` en `/tmp/spike18/home/` (symlink, sin copiar).
Fixtures reales: `crates/agm-core/tests/fixtures/hooks/`. Informe: `docs/spike-a2.md`.
