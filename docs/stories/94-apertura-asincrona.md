# 94 — Apertura de proyecto asíncrona con una sola llamada a WSL
**Objetivo:** Que abrir un proyecto (`open_folder` y `--open`) no ejecute `wsl.exe` en el hilo de UI ni antes de la ventana: pestaña «abriendo…» al instante y una única invocación de WSL.
**Cubre:** FR-71 · S203, S251.
**Referencias:** architecture §14.2 (FR-71); S251; R65.
**Dependencias:** 85, 87
**Paralelizable con:** 93 (ola 6, ver 93).
**Archivos a tocar (94):** `crates/agm-core/src/wslprobe.rs` (nuevo; trait `WslRun`, `open_probe`), `crates/agm-core/src/model.rs` (`Launch.pending_open`), `crates/agm-app/src/main.rs` (`resolve_launch`, `check`/`live`), `crates/agm-ui/src/tabs/` (`open_folder`, `TabState::Opening{gen}`, `finish_open`, error), `crates/agm-core/tests/wsl_hostile.rs`.
**No tocar:** `ensure_started` (95), `save_now` (93).
**Alcance — incluye:**
- `open_probe(runner, distro, socket, path)`: UNA invocación `wsl.exe -d <d> --exec sh -c '<guion fijo>' sh <socket> <ruta>` (argumentos posicionales, nunca interpolados) que imprime `DIR ok|no` y las sesiones de `tmux list-sessions -F`; timeout 10 s. El trait `WslRun` admite un doble con retardo y contador de invocaciones.
- `open_folder` crea la pestaña en `Opening{gen}`, lanza el sondeo con `background_executor().spawn` y completa con `cx.spawn → finish_open(gen,…)`; un resultado con `gen` viejo (pestaña cerrada, reapertura) se descarta. Error o timeout: estado de error accionable con «Reintentar/Cerrar» (reusa `empty_state`). Carpetas de Windows: `std::fs::metadata` en hilo de fondo, sin WSL.
- `resolve_launch` ya no llama a `check_dir`/`list_live`: devuelve `Launch.pending_open`, que la UI abre tras el primer fotograma; la restauración de `state.json` conserva su `list_live` único. Dedup por ruta canónica.
**No incluye:** arranque escalonado de paneles (95).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Carreras (R65): cerrar la pestaña «abriendo…», abrir dos veces la misma ruta, resultados fuera de orden.
2. Inyección vía ruta/socket (casos nuevos en `wsl_hostile.rs`: comillas, `;`, `$()`, saltos de línea, nombres con espacios y no ASCII).
3. NFR-1 con `--open` de 3 rutas: la ventana debe salir antes de resolver ninguna (la medición oficial en la 97).

**Criterios de aceptación**
- Given `wsl.exe` simulado con 2 s de retardo, When se abre un proyecto, Then la UI responde con frames < 16 ms y la pestaña muestra «abriendo…» (FR-71 AC1).
- Given `--open` con 3 rutas, Then la ventana aparece antes de resolver ninguna (FR-71 AC2; prueba de orden de eventos).
- Given una ruta inexistente, Then la pestaña muestra error accionable y no queda «abriendo…» (timeout 10 s) (FR-71 AC3).
- Given el doble de `WslRun`, Then se cuenta ≤ 1 invocación por apertura (FR-71 AC4).
- Given rutas hostiles, Then no hay inyección (`wsl_hostile.rs`).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias con doble de `WslRun`; `wsl_hostile.rs`; Windows real con proyecto WSL y Windows. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-71, S251, R65.

## 🔗 Relacionado
[[85-dividir-tabs]] · [[93-persistencia-robusta]] · [[95-arranque-escalonado]] · `docs/prd.md` §2g · `docs/architecture.md` §14
