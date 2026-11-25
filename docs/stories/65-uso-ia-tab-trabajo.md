# 65 — Panel de uso: tab «Trabajo»
**Objetivo:** Resumen por proyecto: sesiones, tiempo activo, commits del día y estado de stories.
**Cubre:** FR-46 (tab Trabajo).
**Dependencias:** 64.
**Paralelizable con:** — (última de la cadena X antes del cierre).
**Archivos a tocar:** `crates/agm-ui/src/usage_view.rs`, `crates/agm-helper/src/usage.rs`, `crates/agm-core/src/agf.rs`
**Alcance — incluye:**
- Por proyecto: sesiones de Claude (cantidad, últimas 5 con fecha/duración, sin texto), tiempo activo (S120), rama y commits del día (`agm-git::exec`, argv separados), conteo por estado de `PROJECT-STATE.md` (`agf.rs`).
- Proyectos Windows sin transcripts de WSL: sin sesiones, sin error. Solo lectura.
**No incluye:** editar nada; contenido de conversaciones.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Rutas hostiles en `git log`.
2. Sin `.git` o sin `PROJECT-STATE.md`: degradar.

**Criterios de aceptación**
- Given proyectos de fixture, Then se listan sesiones, tiempo, commits y conteo de stories correctos (test).
- Given un proyecto sin git/estado, Then aparece sin error.
- Given la caché y la vista, Then no contienen texto de mensajes.
- Given cerrar el panel, Then 0 lecturas atribuibles.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5b (S107).

## 🔗 Relacionado
[[64-uso-ia-panel-tab-uso]] · `docs/prd.md` §2c · `docs/architecture.md` §10

## Añadido por el orquestador (QA 64 D3)
- En el mensaje de «helper antiguo», `scripts/install-helper.sh` aparece dos veces: dejarlo una sola vez.
