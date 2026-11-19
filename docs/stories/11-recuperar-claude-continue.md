# 11 — Relanzar claude --continue si la sesión murió
**Objetivo:** al detectar sesión tmux inexistente, crearla y lanzar `claude --continue` en el mismo cwd.
**Cubre:** FR-10.
**Dependencias:** 10.
**Alcance — incluye:** detectar `has-session` falso; lanzar `claude --continue` (con `--resume` como fallback si no hay conversación); aviso discreto en el panel; solo para paneles tipo `claude`. **No incluye:** hooks ni `agents --json`.
**Criterios de aceptación**
- Given WSL reiniciado (`wsl --shutdown`), When reabro la app, Then cada panel `claude` vuelve con `claude --continue` en su cwd.
- Given 6 sesiones `claude` muertas, When reabro, Then los 6 relanzan sin colisiones de nombre ni de socket.
- Given un panel `bash` muerto, Then reabre un shell vacío sin `claude`.
**Cómo verificar:** `wsl.exe --shutdown` y reapertura; `tmux -L agm ls`; log de lanzamientos.
**Notas de arquitectura:** architecture §2 (Persistencia).
