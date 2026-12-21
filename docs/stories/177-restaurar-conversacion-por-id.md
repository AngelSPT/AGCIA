# 177 — Restaurar una conversación por su identificador

Restaurar conversaciones solicitadas por identificadores exactos aun si comparten carpeta. Si el proveedor ya no ofrece una sesión, conservar su referencia e informar el resultado.

[PRD §2l](../prd.md) · FR-120 · [Arquitectura §19.4](../architecture.md) · Dependencias 149, 151, 153

**Código** · `agm-core/src/state.rs`, `recover.rs` y las rutas de inicio y reanudación de `agm-ui`.

## Criterios de aceptación

- Con tmux vivo se conserva el proceso. Tras perderlo, cada panel recupera su propia conversación verificada.
- Si falta el identificador o la conversación no está disponible, el usuario puede elegir otra sesión sin sustitución automática.

**Prueba focalizada** · Dos conversaciones de igual carpeta con fixture de IDs distintos se reanudan en sus paneles correctos. ID ausente conserva referencia y da error visible sin sustituirlo por otra sesión.
