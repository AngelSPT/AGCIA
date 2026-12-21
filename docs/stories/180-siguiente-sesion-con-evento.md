# 180 — Ir a la siguiente sesión que requiere atención

Saltar a la siguiente sesión solo ante permiso, error o pregunta pendiente observados por eventos/estados del proveedor. No inferir contenido del prompt.

[PRD §2l](../prd.md) · FR-120 · [Arquitectura §19.4](../architecture.md) · Dependencias 152, 154, 168

**Código** · `agm-core/src/panel.rs`, `agm-ui/src/panel_view.rs` y `tabs/startup.rs`.

## Criterios de aceptación

- El comando recorre las sesiones que requieren atención e ignora sesiones normales y eventos repetidos.
- Si la asociación es ambigua se informa al usuario. Sin candidatos, el foco se conserva.

**Prueba focalizada** · Eventos sintéticos de permiso, error, pregunta, estado normal y repetido. Navegar solo al candidato elegible, ignorar duplicados y no exponer ni inspeccionar texto del prompt.
