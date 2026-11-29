# 105 — Zoom fuente
**Objetivo:** Ctrl++ / Ctrl+− / Ctrl+0 cambian el tamaño de fuente de terminal y editor (8–32 px), persistido.
**Cubre:** FR-84 · S216, S288.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 99, 103.
**Paralelizable con:** 104.
**Archivos a tocar:** `crates/agm-ui/src/zoom.rs` (nuevo), `term_view/{mod,input,paint}.rs`, `code_view*.rs`, `tabs/keys.rs`, `agm-core/src/shortcuts.rs` (3 entradas).
**No tocar:** `agm-theme` (el token 13 sigue siendo el valor por defecto), helper.
**Alcance — incluye:**
- `zoom`: `AtomicU32` 8–32, paso 1, `reset()` = 13; persistido con `save_setting` y cargado al arrancar; celda proporcional (`line = size·18/13`).
- Terminal: `font_px` ya en `ShapeKey`; recalcular cols/filas y reusar la ruta de resize hacia PTY/`tmux` (el `stty size` coincide).
- Editor: recalcular `WrapMap` y barra; las 3 teclas se consumen antes de `input_gate` (AC4) y entran en el registro y el manual (test existente).
- Sin temporizadores: persistir al cambiar, por el escritor coalescente.
**No incluye:** No incluye: zoom por panel, ratón con Ctrl+rueda (fuera de alcance salvo que sea trivial).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Rejilla y tmux desalineados tras el cambio (el resize no se envía).
2. `Ctrl++` depende del layout del teclado (`=` vs `+`): aceptar ambos.
3. Colisión con el atajo de imagen `IMAGE_ZOOM_IN` (ámbito distinto, comprobar en el test de registro).

**Criterios de aceptación**
- Given Ctrl++ ×3, Then terminal y editor crecen; Ctrl+0 vuelve a 13 (FR-84 AC1).
- Given el cambio, Then `stty size` coincide con la rejilla visible (AC2).
- Given reinicio, Then se conserva el zoom (AC3).
- Given el terminal con foco, Then Ctrl++ no llega a la app (AC4).
- Given zoom 8 y 32, Then sin pánico ni filas de altura cero.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias del límite/estado; manual en Windows (rejilla vs `stty`). QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-84.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
