# 146 — Barra de desplazamiento horizontal en el editor
**Objetivo:** Con el ajuste de línea desactivado el editor muestra barra horizontal (arrastre, clic en carril, Mayús+rueda), reutilizando el componente de FR-51/53.
**Cubre:** FR-102 (S235) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (i); `code_view.rs` (`CodeScroll::metrics(Axis)`, `scrollbar()`, `max_hscroll`, `hscroll`), `agm-ui/src/scrollbar.rs`.
**Dependencias:** 144. **Paralelizable con:** 147.
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/editing.rs`.
**No tocar:** `scrollbar.rs` (componente) salvo un añadido mínimo; `docs/` (147).

**Supuestos**
- Revierte S142 solo para el editor/visor de código; con ajuste de línea no hay barra.
- Mover la barra horizontal no cambia el cursor ni el desplazamiento vertical.

**Criterios de aceptación**
- Given línea de 500 columnas sin ajuste, Then barra horizontal con pulgar proporcional; con ajuste, ninguna.
- Given arrastre y clic en el carril, Then cambia solo `hscroll`.
- Given Mayús+rueda, Then desplaza en horizontal.
- Test puro de `metrics(Horizontal)` (extiende `la_barra_del_editor_solo_mueve_el_desplazamiento`).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
