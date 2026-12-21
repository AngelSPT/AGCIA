# 174 — Recuperar colas y confirmar envíos

Persistir cada prompt antes del despacho, distinguir pendiente, confirmado y sin confirmar, y pausar para revisión si la entrega es dudosa. Recuperar cola huérfana sin reasignación silenciosa ni migración destructiva.

[PRD §2l](../prd.md) · FR-118, FR-120 · [Arquitectura §19.3](../architecture.md) · Dependencias 151, 164

**Código** · `agm-core/src/promptq.rs`, `agm-ui/src/tabs/queue_glue.rs` y `queue_modals.rs`.

## Criterios de aceptación

- Tras reiniciar, cualquier entrega dudosa requiere revisión y la cola arranca en pausa. Reasignar requiere confirmar el destino.
- Un evento inequívoco de Codex permite avanzar una sola vez. En caso de error o ambigüedad el texto se conserva y el usuario decide cómo seguir.

**Prueba focalizada** · Simular un fallo antes de la escritura, PTY cerrada, cola llena, reinicio y eventos repetidos/tardíos. El texto queda pendiente o sin confirmar y no se duplica.
