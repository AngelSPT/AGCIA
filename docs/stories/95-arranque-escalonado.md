# 95 — Arranque escalonado de paneles
**Objetivo:** Reducir el pico de arranque simultáneo: la pestaña activa arranca a la vez y el resto pasa por una cola con ≤ 4 paneles en estado «arrancando».
**Cubre:** FR-74 (b) · S207, S254.
**Referencias:** architecture §14.2 (FR-74 b); S254; R64.
**Dependencias:** 94 (comparte `tabs/`)
**Paralelizable con:** — (ola 7; solo con la 96 si se abrió).
**Archivos a tocar (95):** `crates/agm-ui/src/tabs/tree_editor.rs` (`ensure_started`), `crates/agm-ui/src/tabs/mod.rs` (`StartQueue`), `crates/agm-ui/src/term_view/mod.rs` (evento «primer byte» ya existente).
**No tocar:** apertura (94), pintado (89).
**Alcance — incluye:**
- `StartQueue`: los paneles de la pestaña activa arrancan inmediatamente; los demás entran en una cola con pool `START_POOL=4`; un panel sale del pool al primer byte de la PTY o a los 3 s; el avance es por evento (sin temporizador en reposo).
- `START_POOL` es una constante revertible a 10 sin otros cambios (R64).
- Un panel de pestaña nueva arranca al crearse como hasta ahora.
**No incluye:** mediciones NFR-7 (97).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Que no empeore NFR-7 (menos paralelismo): se decide con la medición de la 97; si empeora, se revierte a 10.
2. Cola y cierre de pestañas: un panel cerrado en cola se saca de ella; cambio de pestaña activa durante el arranque promueve sus paneles al frente.
3. 0 wakeups extra en reposo.

**Criterios de aceptación**
- Given 10 paneles en 3 pestañas, When arranca la app, Then la pestaña activa muestra prompt antes que las demás y nunca hay más de 4 de las otras en estado «arrancando» (FR-74 AC3; test del planificador puro).
- Given un panel que no produce bytes, Then sale del pool a los 3 s.
- Given el cambio de pestaña activa mientras hay cola, Then sus paneles pasan al frente.
- Given `START_POOL=10`, Then el comportamiento es el previo (prueba de equivalencia).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias del planificador `StartQueue` (puro); humo en Windows real con 10 paneles (sin medir). QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-74 (b), S254, R64.

## 🔗 Relacionado
[[94-apertura-asincrona]] · [[97-cierre-v1-6-nfr]] · `docs/prd.md` §2g · `docs/architecture.md` §14
