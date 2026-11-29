# 92 — Perfil release (LTO thin, PDB) y mejoras menores del editor
**Objetivo:** Compilación más rápida y binario más ajustado sin `panic=abort`, más tres mejoras puntuales del editor.
**Cubre:** FR-74 (a, c) · S206.
**Referencias:** architecture §14.2 (FR-74 a/c); R66.
**Dependencias:** 84
**Paralelizable con:** 91 (ola 5; zonas disjuntas).
**Archivos a tocar (92):** `Cargo.toml` (`[profile.release]`, `[profile.dev.package."*"]`), `crates/agm-core/src/editor.rs` (`Document::line`, `undo`), `crates/agm-ui/src/edit.rs` y `code_view/` solo en la llamada a `WrapMap::update_line`.
**No tocar:** terminal, árbol, helper.
**Alcance — incluye:**
- `[profile.release] lto="thin", codegen-units=1, debug=1, split-debuginfo="packed"`; sin `panic="abort"` (hay `catch_unwind`). Opcional `[profile.dev.package."*"] opt-level=2`. El PDB se copia junto al .exe en `scripts/`.
- Test que provoca un pánico en cada uno de los 4 `catch_unwind` (`treeops`, `imgview`, `input_gate`, `fsops/queue`) y comprueba que se captura (FR-74 AC2).
- `Document::line` con una sola asignación; `undo: VecDeque` (`pop_front`); Enter con ajuste de línea actualiza solo la línea afectada del `WrapMap` (contador `wrap_full_rebuilds`, `test-hooks`).
**No incluye:** arranque escalonado (95), medición de tamaño/arranque (97).

**Riesgos técnicos que Dev y QA deben cubrir**
1. `lto=thin` + `codegen-units=1` alarga la compilación release; no debe romper `scripts/sync-win.sh` ni el tiempo de `check.sh` más de lo razonable.
2. El parche de `vendor/gpui-pre-windows` debe seguir compilando con LTO.
3. El `WrapMap::update_line` para Enter debe cubrir ajuste de línea con inserciones multilínea.

**Criterios de aceptación**
- Given `cargo build --release`, Then produce el .exe y su PDB y arranca (FR-74 AC1; tamaño y arranque no peor, medidos en la 97).
- Given un pánico inducido en cada punto de `catch_unwind`, Then se captura y la app sigue (FR-74 AC2).
- Given un archivo de 50 000 líneas con ajuste, When Enter o pegado, Then no hay reconstrucción completa del `WrapMap` (contador) (FR-74 AC4).
- Given `Document::line` y `undo`, Then las pruebas del editor existentes pasan.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias del editor y de los `catch_unwind`; compilación release local. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-74.

## 🔗 Relacionado
[[84-check-fmt-lints]] · [[95-arranque-escalonado]] · [[97-cierre-v1-6-nfr]] · `docs/prd.md` §2g · `docs/architecture.md` §14
