# 178 — Comparar los cambios externos antes de resolver un conflicto

Antes de recargar o resolver un conflicto, comparar buffer y disco y permitir revisar diferencias. Cancelar conserva buffer, selección, undo y prompts sin alterar archivos.

[PRD §2l](../prd.md) · FR-120 · [Arquitectura §19.4](../architecture.md) · Dependencias 133, 139

**Código** · `crates/agm-core/src/editor.rs` recarga/conflicto, `crates/agm-ui/src/` vista diff y acciones del editor.

## Criterios de aceptación

- Comparar muestra diferencias entre el texto local y la versión del disco sin modificar ninguno.
- Cancelar conserva cambios, cursor y deshacer. Recargar o sobrescribir exige una decisión explícita ante conflicto.

**Prueba focalizada** · Fixture con cambios divergentes en memoria y disco. Comparar, cancelar y comprobar estado idéntico. Luego elegir resolución explícita y verificar contenido guardado.
