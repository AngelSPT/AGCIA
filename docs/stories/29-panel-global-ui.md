# 29 — Panel global (UI)
**Objetivo:** mostrar de un vistazo qué proyecto espera atención, con el diseño aprobado por el usuario.
**Cubre:** FR-12 (UI), FR-24, NFR-8/9, S40.
**Dependencias:** 28, 24 (tokens y estados vacíos), **puerta estética aprobada** (ver README). Hito v1-04.
**Alcance — incluye:**
- **Driver del modelo (story 28, QA 28):** hilo/temporizador que conecta helper → `SessionBook::apply_hook`, llama `on_connect()` en cada (re)conexión, `reconcile_due`→`fetch_agents`→`apply_agents`, `tick` y emite `Event::Sessions` con `take_changed`. Además (QA 28 O1/O2): en `apply_agents`, sesión con hooks en WaitingPermission + listado `busy` ≥ 10 s tras el último evento → Working y limpia `pending` (permiso aceptado en el TUI con herramienta larga); `waitingFor:"input needed"` del listado → WaitingInput (no permiso). Los recuentos excluyen Ended (`Snapshot::live_count`).
- Implementar exactamente la maqueta/capturas aprobadas: tarjeta por proyecto + sesiones «externas»; indicadores con colores `status.*` siempre acompañados de glifo y texto; «trabajando» = glifo estático + hora de inicio absoluta (sin contadores ni pulsos, S35); clic en tarjeta enfoca pestaña/panel (`Command::Focus`).
- Estados vacíos (sin sesiones, helper sin hooks instalados con acción `install-hooks`).
- Cero literales; capturas de todos los estados (trabajando, permiso, espera, terminado, error, externo, vacío).
**No incluye:** botones allow/deny (30), toasts (31), coste/tokens (FR-14, v2).
**Criterios de aceptación**
- Given la maqueta aprobada, Then las capturas de la implementación coinciden en estructura/jerarquía y el usuario las aprueba.
- Given un `PermissionRequest`, When llega, Then la tarjeta del proyecto muestra «esperando permiso» en < 1 s.
- Given cada estado, Then el significado se entiende sin color (glifo/texto) y pasa NFR-8.
- Given el panel abierto y 6 `claude` inactivos 5 min, Then NFR-6 < 1 % (sin temporizadores).
**Cómo verificar:** capturas de cada estado revisadas por QA; `idle.ps1`; manual con 2 sesiones reales.
**Notas de arquitectura:** §8.2 (Panel y puerta estética), §8.1.

## Implementación (Dev, rama del worktree agent-aaa4df2dccae6ea78)
- Core: `panel_driver` (driver + `HelperPool::subscribe_hooks/ensure`), `clock` (hora local), O1/O2 y `next_due` en `panel`, `Event::Panel`. UI: `panel_view`, pestaña fija «Panel» en `tabs`, estado en la cabecera de panel (`panes`) y en la barra de estado. Detalle y cadencia en `docs/architecture.md` §8.2.
- Verificación: `crates/agm-core/tests/panel_driver.rs` (helper real aislado: permiso en ms, ciclo completo, 0 vueltas en reposo), `bench/dev29.ps1` + `bench/run29.sh` + `bench/hook29.sh` + `bench/real29.py` (app real con helper aislado, hooks de prueba y `claude` real con config temporal), capturas en `docs/qa/capturas-29/`.
