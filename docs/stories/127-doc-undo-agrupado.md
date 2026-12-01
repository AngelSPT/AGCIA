# 127 — Deshacer agrupado y edición atómica en Document
**Objetivo:** `Document` admite operaciones de varias ediciones como UN paso de deshacer y un reemplazo externo deshacible, sin cambiar el comportamiento actual con una sola edición.
**Cubre:** FR-95/100/101/102 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (a); `crates/agm-core/src/editor.rs` (`Edit`, `record`, `undo`, `redo`, `replace`, `mark_saved`).
**Dependencias:** —. **Paralelizable con:** 126.
**Archivos a tocar:** `crates/agm-core/src/editor.rs` (+ tests).
**No tocar:** `agm-ui` (los llamadores actuales siguen compilando: `undo()/redo()` mantienen su firma o se adapta lo mínimo).

**Supuestos**
- S308: `undo: VecDeque<Step{edits, before, after}>`; `record()` fusiona solo con 1 `Edit`.
- API: `batch(&[(Range<usize>,String)], sel_after)` (posiciones originales, aplicado de atrás hacia delante) y `adopt_external(new_text)` (prefijo/sufijo común, una edición con barrera, no marca dirty por sí misma).

**Criterios de aceptación**
- Given los tests actuales de `editor.rs`, Then pasan sin modificar (R89).
- Given `batch` con 300 ediciones, Then un `undo` las revierte todas y un `redo` las rehace; `revision` sube una vez.
- Given `adopt_external`, Then `undo` devuelve el texto previo y deja el documento sucio (R11).
- Given rangos solapados o fuera de rango en `batch`, Then error sin pánico y sin cambios.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
