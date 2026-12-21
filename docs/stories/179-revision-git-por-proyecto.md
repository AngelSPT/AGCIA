# 179 — Revisar los cambios Git de un proyecto

Recorrer cambios Git del proyecto elegido y mostrar diffs de solo lectura. No atribuir cambios a sesiones o prompts sin evidencia.

[PRD §2l](../prd.md) · FR-120 · [Arquitectura §19.4](../architecture.md) · Dependencias 137, 141

**Código** · `agm-core/src/gitmarks.rs`, `diffbase.rs`, `agm-ui/src/code_view/diffmarks.rs` y `panel_view.rs`.

## Criterios de aceptación

- La lista respeta el proyecto elegido y permite avanzar entre archivos con cambios.
- Consultar las diferencias conserva el índice, el árbol de trabajo y los archivos sin seguimiento.

**Prueba focalizada** · Repositorio fixture con staged, unstaged, archivo nuevo y dos proyectos. Verificar lista y diff bajo proyecto correcto, lectura solamente y ausencia de atribución especulativa.
