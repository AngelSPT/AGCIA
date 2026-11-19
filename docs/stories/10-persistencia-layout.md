# 10 — Persistencia completa del layout
**Objetivo:** restaurar pestañas, paneles, tamaños, cwd y archivo abierto tras cerrar/reabrir.
**Cubre:** FR-9, NFR-7; criterio MVP del PRD §5.
**Dependencias:** 09.
**Alcance — incluye:** serializar el árbol de divisiones y tamaños; restaurar paneles de forma asíncrona tras el primer frame; guardado en cambios (debounce) y al cerrar; hueco para "archivo abierto" (lo usa la 14). **No incluye:** relanzar sesiones muertas (11).
**Criterios de aceptación**
- Given 3 proyectos (2 WSL, 1 Windows) con 2–3 paneles, When cierro y reabro, Then pestañas, paneles, tamaños y cwd son idénticos y los `claude` siguen vivos (mismo PID).
- Given 10 paneles, When reabro, Then último panel con prompt visible < 2 s (NFR-7, cronómetro interno).
**Cómo verificar:** `--bench remote` / cronómetro interno; test de ida y vuelta de `state.json`; comparar `pgrep claude`.
**Notas de arquitectura:** architecture §2 y §3 (arranque/restauración).
