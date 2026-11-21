# 23 — Marco rediseñado y migración de los literales al tema
**Objetivo:** aplicar el sistema visual al marco de la app (pestañas, divisiones/foco de paneles, barra de estado, diálogos y menús) y hacer bloqueante `no_literals`.
**Cubre:** FR-22 (marco), FR-21 (ningún literal), NFR-8, NFR-9; R12.
**Dependencias:** 21, 22. Hito v1-02.
**Alcance — incluye:**
- Barra de pestañas, divisores, borde/foco de panel (acento solo en foco), barra de estado, diálogos y menús con tokens; hover/foco con transición ≤ 150 ms usando solo el `Motion` de la 24 si ya está (si no, sin animación).
- Migrar los 120 literales pendientes del inventario de `no_literals` (story 21, `efd1a21`: 130 detectados, 10 exceptuados; incluye `agm-core/src/term.rs`: el terminal debe leer `theme.terminal`, también para responder OSC 4/10/11) al tema; antes de `BLOCKING=true`, pasar el contexto de las excepciones de `term_view.rs` a constantes nombradas; revisar a ojo la selección del terminal `#322721` (1,30:1 frente a bg; alternativa: texto seleccionado en `fg.primary`) en un único cambio, con capturas antes/después de cada pantalla del marco en `docs/qa/` (o carpeta de capturas del proyecto).
- **Confirmación al cerrar pestaña (S42, usuario 2026-11-20):** `Ctrl+Shift+W` y el × piden confirmación con el diálogo de la maqueta (`Componentes`) si algún panel de la pestaña tiene un proceso distinto del shell en primer plano (p. ej. `claude`); si todos están en el shell, cierran sin preguntar. Casilla «No volver a preguntar» persistida. `Ctrl+Shift+K` = cerrar la pestaña SIN terminar sus sesiones (siguen vivas y se reenganchan al reabrir la carpeta; sin confirmación), S43.
- `no_literals` pasa a bloqueante en `scripts/check.sh` y CI; `theme-allow.txt` revisado.
- Sin cambios funcionales: el estado del usuario (`state.json`, nombres `agm`, socket `-L agm`) no se migra ni se renombra (S30).
**No incluye:** estados vacíos y animaciones (24), árbol/visor/paleta (25), panel global (29).
**Criterios de aceptación**
- Given `scripts/check.sh`, When corre, Then `no_literals` es bloqueante y pasa con 0 literales fuera de las excepciones justificadas.
- Given las capturas antes/después de pestañas, paneles, barra de estado y diálogos, Then la jerarquía visual es la del sistema (negro/blanco/grises, beige solo en foco/selección) y todo texto pasa NFR-8.
- Given un `state.json` del MVP, When abro la app, Then se restaura idéntico (sin migración).
- Given `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-6 sigue < 1 %.
**Cómo verificar:** `scripts/check.sh`; capturas revisadas por QA; `idle.ps1` y `ram.ps1` (RAM +≤ 10 MB acumulado con la 22); restauración manual con un `state.json` existente.
**Notas de arquitectura:** §8.1 (NFR-9), R12 (un único PR de migración con capturas).
