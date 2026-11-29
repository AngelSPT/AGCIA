# 91 — Terminal: escritura ConPTY no bloqueante, historial 0 con tmux, `advance` troceado, salir del modo copia y tope OSC 52
**Objetivo:** Robustez y memoria de la ruta PTY→alacritty→UI: `ConPty::write` no bloquea la UI, sin historial interno con tmux, el lock del terminal se retiene poco y teclear sale del modo copia.
**Cubre:** FR-73 (P8, P9) · FR-75 (R3) · FR-77 (R4, OSC 52) · S204, S205, S208, S210, S255, S257.
**Referencias:** architecture §14.2 (FR-73/75/77); S255, S257; R62, R63.
**Dependencias:** 87, 89
**Paralelizable con:** 92 (ola 5; zonas disjuntas).
**Archivos a tocar (91):** `crates/agm-core/src/conpty.rs` (cola + hilo escritor), `crates/agm-core/src/term.rs` (`scrolling_history`, tope OSC 52), `crates/agm-core/src/session.rs` (`advance` troceado), `crates/agm-ui/src/term_view/input.rs` (modo copia).
**No tocar:** `paint.rs`/`rows.rs` (89).
**Alcance — incluye:**
- `ConPty::write` encola en un canal acotado (teclado ≤ 64 KiB, pegado ≤ 1 MiB con backpressure al emisor del pegado); un hilo escritor por PTY hace el `write_all`; al llenarse se descarta con una línea de log; `close` cierra el canal y el hilo termina.
- `scrolling_history = 0` cuando hay tmux (el scrollback es el de tmux, S204); sin tmux (ConPTY directo) se mantiene el valor actual.
- P9: el lector llama a `advance` en trozos ≤ 16 KiB soltando el lock entre trozos; contador de espera máxima del lock de `paint` bajo `test-hooks` (para la 97).
- R4: en `on_key`, con `copy_mode` y tecla imprimible o Intro, se llama a `cancel_copy` (síncrono) y solo después se entrega la tecla; `copy_mode` se limpia de forma optimista.
- OSC 52: escrituras > 100 KB se descartan con línea de log (nada se copia, no se bloquea).
**No incluye:** `save_now`/persistencia (93), pintado (89).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Trocear `advance` no debe partir secuencias de escape: la máquina de estados de alacritty persiste; prueba con una secuencia partida en cada byte (R62).
2. Descartar entrada al llenar la cola es pérdida de datos: solo ante un PTY que no drena; el pegado grande usa backpressure (R63).
3. `cancel_copy` entre rueda y tecla: orden estricto (la tecla no puede adelantarse a la salida del modo).

**Criterios de aceptación**
- Given un PTY que no drena (test), When la UI llama a `write` repetidamente, Then ninguna llamada bloquea > 16 ms (FR-75 AC2).
- Given rueda → modo copia → teclear «ls» + Intro, Then ejecuta `ls` sin Esc (FR-77 AC1; Windows real con tmux).
- Given OSC 52 de 1 MB, Then no se copia nada ni se bloquea (FR-77 AC2).
- Given tmux, Then el historial de alacritty es 0 (test) y la RAM por panel baja (la cifra la mide la 97, FR-73 AC4).
- Given una secuencia de escape partida por trozos, Then el estado final de la rejilla es idéntico al de un `advance` único.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias (cola, troceo, tope OSC 52), prueba con PTY simulado que no drena; Windows real para el modo copia. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-73/75/77, S255, S257, R62, R63.

## 🔗 Relacionado
[[87-panico-mutex-toast]] · [[89-terminal-pintado-cache]] · [[97-cierre-v1-6-nfr]] · `docs/prd.md` §2g · `docs/architecture.md` §14
