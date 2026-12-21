# 173 — Revisar los archivos pendientes al cerrar o desacoplar

Comprobar todos los archivos afectados antes de cerrar o desacoplar. Si el usuario cancela, una escritura falla o surge un conflicto, mantener accesibles los editores y las modificaciones pendientes.

[PRD §2l](../prd.md) · FR-116 · [Arquitectura §19.2](../architecture.md) · Sin dependencias nuevas

**Código** · `guard_window`, `guard_viewer` y `proceed_editor` en `crates/agm-ui/src/tabs/tree_editor.rs`.

## Criterios de aceptación

- Guardar todos procesa los archivos del ámbito elegido. Cancelar durante la revisión conserva todo lo pendiente.
- Desacoplar A deja B intacto. Un error detiene el cierre sin omitir archivos ni sobrescribir un conflicto.

**Prueba focalizada** · Con A1/A2 y B1 modificados, recorrer cierre global y desacople de A. Cancelar tras guardar A1 y verificar restantes editables. Inyectar fallo y conflicto sin sobrescritura.
