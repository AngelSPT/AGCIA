# 132 — Edición asistida en el editor
**Objetivo:** Cablear `assist` en el editor: Intro, Ctrl+/, Alt+↑/↓ (mover), Ctrl+Alt+Shift+↑/↓ (duplicar, S322: QA 126) y pares de cierre; cada comando es un paso de deshacer.
**Cubre:** FR-100 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (g); `editing.rs::edit_key` (hoy devuelve `false` con `alt`); story 129.
**Dependencias:** 126, 129, 130. **Paralelizable con:** 133.
**Archivos a tocar:** `crates/agm-ui/src/code_view/editing.rs`, `crates/agm-ui/src/edit.rs`, `crates/agm-core/src/file_menu.rs` (comando «Alternar comentario»).
**No tocar:** `shortcuts.rs`, `findbar.rs` salvo conflicto trivial.

**Supuestos**
- `edit_key` atiende `alt` sin `control` para estos chords; AltGr (`control+alt`) sigue por WM_CHAR/WM_SYSCHAR.
- Sin lenguaje conocido, Ctrl+/ muestra un aviso (`set_notice`).

**Criterios de aceptación**
- Given Intro tras `{`, Then sangra +1; Ctrl+/ sobre 3 líneas comenta y descomenta.
- Given Alt+↓ y Ctrl+Alt+Shift+↓, Then mueve/duplica la línea o selección y un Ctrl+Z revierte el comando completo.
- Given escribir `(`, Then `()` con cursor dentro; `)` sobrescribe.
- Given texto con altgr (p. ej. `@` con Ctrl+Alt), Then sigue funcionando.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
