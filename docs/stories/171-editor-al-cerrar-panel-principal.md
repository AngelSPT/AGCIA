# 171 — Conservar el editor al cerrar la terminal principal

Conservar la vista viva del editor al cerrar la terminal principal, reubicando sus claves con `rekey_tab_session` antes del siguiente render.

[PRD §2l](../prd.md) · FR-115 · [Arquitectura §19.1](../architecture.md) · Sin dependencias nuevas

**Código** · `crates/agm-ui/src/tabs/panes_ops.rs` `close_pane_at`, `tree_editor.rs` `rekey_tab_session`, referencia `layout_glue.rs`.

## Criterios de aceptación

- El panel superviviente hereda las claves de árbol, visor, maximizado y datos del proyecto antes del siguiente render.
- Una prueba automática cubre el cierre principal y el secundario. Los cambios externos llegan al visor conservado.

**Prueba focalizada** · En Windows, editar dos archivos sin guardar y cerrar la terminal principal. Comprobar la identidad del visor, texto, selección, cursor, deshacer, expansión del árbol y guardado. Repetir al cerrar la secundaria y con el visor maximizado.
