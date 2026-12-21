# 175 — Historial de Codex y atribución por proyecto

Recorrer todo el lote antes de truncar, resolver contextos por índice ID/ruta/proyecto/fecha y actualizar atribución cuando llegan metadatos fiables. No persistir texto de conversación.

[PRD §2l](../prd.md) · FR-119 · [Arquitectura §19.4](../architecture.md) · Dependencias 149, 153, 155

**Código** · `crates/agm-helper/src/transcripts.rs` recorrido/contexto, `usage.rs` refresco de caché.

## Criterios de aceptación

- La sesión del proyecto situada tras 2.000 entradas ajenas sigue visible. Los recortes se indican.
- La atribución corregida coincide con una caché nueva y conserva los totales.

**Prueba focalizada** · Fixture con más de 2.000 registros y sesión reciente al final. Aparece y su contexto se resuelve en lote. Completar carpeta tras indexación y verificar proyecto correcto, acumulados y totales.
