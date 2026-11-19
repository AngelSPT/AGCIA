# 02 — Fase cero: script de sesión tmux y agm.conf
**Objetivo:** comando que crea/reanuda la sesión tmux `agm` por proyecto y terminal, con `agm.conf` promovido desde el spike.
**Cubre:** FR-1, FR-2, FR-3; criterio "Fase cero" del PRD §5.
**Dependencias:** ninguna (independiente de la app, S6).
**Alcance — incluye:** `tmux/agm.conf` (desde `spike/tmux/agm.conf`: `allow-passthrough on`, `focus-events on`, `extended-keys on`, RGB, historial); `tmux/agm-session` (bash): `agm-session <proyecto> <n> <cwd>` ⇒ `tmux -L agm -f agm.conf new -A -s <proyecto>-<n> -c <cwd>`; `agm-session --list` lista solo el socket `agm` y por separado las de `agf` (sin tocarlas). **No incluye:** integración con la app, instalación de claude.
**Criterios de aceptación**
- Given tmux 3.4, When ejecuto el comando dos veces para el mismo proyecto/n, Then `tmux -L agm ls` muestra una única sesión y la 2.ª ejecución se reengancha.
- Given sesiones `agf` existentes, When ejecuto el script y `--list`, Then siguen intactas (mismos nombres y PIDs) y se listan aparte.
- Given una sesión del script, When abro `claude` desde Windows Terminal, Then pasa el checklist PRD §4 (colores, alt-screen, ratón, paste, foco, Shift+Enter, DEC 2026).
**Cómo verificar:** `bash tmux/agm-session demo 1 ~; bash tmux/agm-session demo 1 ~ </dev/null; tmux -L agm ls | wc -l` (=1); `tmux ls` antes/después para `agf`; checklist manual en WT.
**Notas de arquitectura:** architecture §2 (Persistencia); PRD P4.
