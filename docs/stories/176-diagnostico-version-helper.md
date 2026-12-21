# 176 — Diagnóstico del helper por agente

Mostrar la compilación y la versión conectada, capacidades efectivas, configuración detectada y último evento por agente. Un helper antiguo debe señalar función afectada y acción disponible.

[PRD §2l](../prd.md) · FR-119, FR-120 · [Arquitectura §19.4](../architecture.md) · Dependencias 149, 166, 167

**Código** · `agm-helper/src/main.rs`, `agm-core/src/helper_install.rs`, `panel_driver.rs` y `agm-ui/src/tabs/diag_glue.rs`.

## Criterios de aceptación

- Las capacidades distinguen un helper antiguo aunque comparta protocolo y número de versión.
- Configurar un solo agente no marca los demás como disponibles. Se puede identificar la acción pendiente sin revelar conversaciones.

**Prueba focalizada** · Fixtures helper v1.9 y actual, y configuraciones de un solo proveedor. Comprobar versión, capacidades por agente y mensaje accionable sin marcar cobertura global como completa.
