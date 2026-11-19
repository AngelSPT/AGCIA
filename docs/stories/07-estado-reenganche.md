# 07 — state.json y reenganche de la sesión tmux
**Objetivo:** guardar/leer el estado de la app y reengancharse a la sesión tmux viva al reabrir (1 proyecto, 1 terminal).
**Cubre:** FR-9 (parcial), FR-1.
**Dependencias:** 05.
**Alcance — incluye:** `agm-core::state` (`%APPDATA%\agm\state.json`, escritura atómica `.tmp`+rename, versión de esquema, tolerante a campos desconocidos); `config.toml`; reenganche con `new -A`. **No incluye:** varias pestañas/paneles (stories 08–10), relanzar con `--continue` (11).
**Criterios de aceptación**
- Given un terminal con `claude` activo, When cierro la ventana y la reabro, Then se reconecta a la misma sesión (mismo PID de `claude`).
- Given un `state.json` corrupto o de versión futura, When arranca la app, Then abre con estado vacío y deja copia `.bad`, sin panic.
- Given un corte durante la escritura, Then el `state.json` previo sigue siendo válido.
**Cómo verificar:** `cargo.exe test -p agm-core state::`; manual: `tmux -L agm ... pgrep claude` antes/después.
**Notas de arquitectura:** architecture §2 (Estado y config, Persistencia).
