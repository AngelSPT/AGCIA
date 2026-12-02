# 136 — Varios archivos: ranuras y barra de pestañas
**Objetivo:** `CodeView` mantiene varios archivos abiertos (ranuras con `EditState` conservado) con barra de pestañas (● modificado, ✕, medio clic, Ctrl+W) y confirmación al cerrar con cambios; estado persistido por proyecto.
**Cubre:** FR-97 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (d); `code_view.rs`, `code_view/editing.rs` (`guard`, `Next`), `tabs/tree_editor.rs`, `openfiles.rs` (133).
**Dependencias:** 127, 133, 134. **Paralelizable con:** 137.
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/{editing,filebar}.rs`, `crates/agm-ui/src/tabs/tree_editor.rs`.
**No tocar:** `file_menu.rs`, `shortcuts.rs`.

**Supuestos**
- Un solo `Entity<CodeView>` por pestaña de proyecto (S313); ranura inactiva conserva rope y undo y descarta el resaltador.
- Abrir desde árbol/paleta/enlace activa la ranura existente o crea una.

**Criterios de aceptación**
- Given abrir 3 archivos, Then 3 pestañas; cambiar conserva cursor, selección y undo.
- Given cerrar uno modificado, Then pregunta; cancelar lo conserva.
- Given reinicio, Then se restauran las pestañas abiertas del proyecto.
- Given renombrar/borrar un archivo abierto desde el árbol, Then la ranura se actualiza o cierra (`retarget`/`file_deleted`).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i

**Nota de QA 133 (orquestador):** `Tab::to_state` hoy pone `files: None`; esta story debe rellenar `files` en `to_state` y leerlo en `from_state` (persistencia real de los archivos abiertos). El historial de posiciones puede apuntar a un archivo ya cerrado: la UI debe reabrirlo o saltarlo.
