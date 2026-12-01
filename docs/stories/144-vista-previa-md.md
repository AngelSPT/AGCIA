# 144 — Vista previa de Markdown
**Objetivo:** Ctrl+Shift+V (y botón en la cabecera) abre un panel derecho con `MdView` reutilizado que se actualiza al teclear (debounce 150 ms), sincroniza el desplazamiento y resuelve enlaces/imágenes relativos.
**Cubre:** FR-99 (S232) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (f); `md_view/mod.rs` (`MdView::new/set_source/set_context`, `MdContext`), `code_view.rs`; stories 142, 143.
**Dependencias:** 126, 142, 143. **Paralelizable con:** 145.
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/{editing,mdpreview}.rs`, `crates/agm-core/src/file_menu.rs` (comando «Vista previa de Markdown»).
**No tocar:** `md_view/` salvo un añadido mínimo y justificado; `shortcuts.rs`.

**Supuestos**
- Una sola implementación de render (`agm-md` + `md_view`); parseo fuera del hilo de UI; > 1 MiB se previsualiza el primer MiB con aviso.
- Sincronía por `block_lines`, editor maestro.

**Criterios de aceptación**
- Given editar una tabla, Then la vista se actualiza tras el debounce.
- Given cambiar de tema, Then la vista se repinta.
- Given clic en `[x](./otro.md)`, Then abre ese archivo (FR-67).
- Given archivo de 2 MB, Then no congela la UI y avisa del recorte.
- Given grep del código, Then la vista previa y el manual usan `agm-md`/`MdView`.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
