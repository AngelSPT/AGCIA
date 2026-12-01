# 134 — Multicursor en el editor
**Objetivo:** `EditState` con cursores extra: Ctrl+clic, Ctrl+D, Alt+Shift+L, selección en columna, escribir/borrar/pegar y comandos de edición asistida en todos, un solo Ctrl+Z.
**Cubre:** FR-101 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (h); `edit.rs` (`EditState`, `WrapMap`, `wrap_edits`); stories 131, 132.
**Dependencias:** 131, 132. **Paralelizable con:** 135.
**Archivos a tocar:** `crates/agm-ui/src/edit.rs`, `crates/agm-ui/src/code_view/editing.rs`, `crates/agm-core/src/file_menu.rs` (comando «Seleccionar siguiente coincidencia»).
**No tocar:** `shortcuts.rs`.

**Supuestos**
- `extra: Vec<Sel>` vacío = camino actual sin cambios (R92).
- Ctrl+clic solo en el editor (no choca con FR-66 del terminal). Esc deja un cursor.

**Criterios de aceptación**
- Given Ctrl+D ×3 sobre «foo», escribir «bar», Then los 3 cambian y un Ctrl+Z los revierte.
- Given Ctrl+clic en tres puntos, Then 3 carets dibujados; pegar inserta en todos.
- Given Alt+Shift+arrastre en columna, Then selección rectangular.
- Given 1 000 cursores, Then no se congela (prueba funcional).
- Given Ctrl+clic en el terminal, Then sigue abriendo enlaces (FR-66).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i

**Nota de QA 131 (orquestador):** tras escribir con varias selecciones, `CursorSet::map_through` deja el texto insertado seleccionado; al teclear, la UI debe colapsar cada selección a cursor al final de lo insertado. Ctrl+D no añade una aparición adyacente a una ya seleccionada (se fusionaría): devuelve `false`.
