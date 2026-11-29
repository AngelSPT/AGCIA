# 93 — Persistencia robusta: distro en `to_wsl`, `save_now` asíncrono, desacoplados en disco y `dead_pane` estable
**Objetivo:** Cerrar el backlog de QA 05–16 de persistencia: `to_wsl` respeta la distro, guardar no bloquea la UI, los desacoplados sobreviven al reinicio y el test intermitente deja de serlo.
**Cubre:** FR-77 (R5) · S210, S258.
**Referencias:** architecture §14.2 (FR-77); S258.
**Dependencias:** 85
**Paralelizable con:** 94 (ola 6; tocan `tabs/` en submódulos distintos: `startup.rs` frente a `open`; si se solapan, resuelve la segunda en fusionar).
**Archivos a tocar (93):** `crates/agm-core/src/model.rs` (`to_wsl(distro, path)`, `remember_detached`), `crates/agm-core/src/state.rs` (escritor), `crates/agm-ui/src/tabs/startup.rs` (`save_now`/`save_soon`), `crates/agm-core/tests/dead_pane.rs`.
**No tocar:** apertura (94), terminal (91).
**Alcance — incluye:**
- `to_wsl` recibe la distro de la pestaña (los llamadores ya la tienen); caso de prueba con distro ≠ predeterminada.
- `save_now`: el snapshot se clona en la UI y se serializa y escribe en un hilo escritor con coalescencia (gana el último); al cerrar se espera con tope 2 s.
- `remember_detached` persiste en `state.json` por el mismo escritor; reiniciar conserva los desacoplados.
- `dead_pane`: esperas por sondeo con tope y `remain-on-exit` explícito (carrera con el respawn); 50/50 ejecuciones seguidas.
**No incluye:** otros puntos del backlog (OSC 52 y modo copia están en la 91).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Escritura atómica (temporal + rename) y coalescencia: un cierre inmediato no debe perder el último estado.
2. `state.json` corrupto: mantener el comportamiento actual (`.bad`).
3. El escritor no puede retener un `Mutex` de UI al serializar.

**Criterios de aceptación**
- Given una ruta de una distro no predeterminada, Then `to_wsl` la traduce con esa distro (FR-77 AC3).
- Given un layout grande, When se cierra, Then `save_now` tarda < 16 ms en el hilo de UI (FR-77 AC4; prueba de humo).
- Given sesiones desacopladas, When se reinicia la app, Then se conservan (FR-77 AC5).
- Given `cargo test -p agm-core --test dead_pane` 50 veces, Then 50/50 pasan (FR-77 AC6).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias de `model`/`state`, repetición de `dead_pane` en WSL, reinicio real en Windows. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-77, S258.

## 🔗 Relacionado
[[85-dividir-tabs]] · [[94-apertura-asincrona]] · `docs/prd.md` §2g · `docs/architecture.md` §14
