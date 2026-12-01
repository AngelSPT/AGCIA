# 130 — Banda de buscar/reemplazar e ir a línea
**Objetivo:** Ctrl+F/Ctrl+H/Ctrl+G/F3 en el editor: banda con opciones, contador «n de N», resaltado de coincidencias, reemplazar y reemplazar todo (un Ctrl+Z) e ir a línea.
**Cubre:** FR-95 (S228) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (b); `code_view/editing.rs` (`edit_key`, `render_edit_body`), `code_view.rs` (`goto`, `clamp_goto`); stories 126–128.
**Dependencias:** 126, 127, 128. **Paralelizable con:** 131.
**Archivos a tocar:** `crates/agm-ui/src/code_view/findbar.rs` (nuevo), `code_view.rs`, `code_view/editing.rs`, `crates/agm-core/src/file_menu.rs` (comandos «Buscar», «Ir a línea»).
**No tocar:** `shortcuts.rs` (126), `edit.rs` salvo lo mínimo.

**Supuestos**
- Búsqueda en hilo de fondo con generación y debounce 60 ms sobre un `Arc<str>` del documento; recalcula al cambiar `revision`.
- Con el foco en terminal estos atajos no actúan (FR-35 AC5). Esc cierra y devuelve el foco.

**Criterios de aceptación**
- Given «foo» en un archivo grande, Then se resaltan las visibles y el contador cuenta sin bloquear la UI.
- Given Ctrl+H «Reemplazar todo» de 300 coincidencias, Then un solo Ctrl+Z las deshace.
- Given regex inválida, Then indicación en la banda, sin pánico.
- Given Ctrl+G «42:7» y «9999», Then cursor en 42:7 y en la última línea.
- Given Intro/Mayús+Intro/F3, Then siguiente/anterior con vuelta al principio.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
