# Historia 191 — AGCIA Remote en Desktop

Como usuario de Desktop, quiero autorizar a un dispositivo para consultar el estado de las sesiones de un proyecto y poder retirarle el acceso de inmediato.

## Alcance y dependencias

Seguir el [PRD §10](../prd.md), la [arquitectura §21](../architecture.md) y el contrato 1.0.0 de Mobile (`4179d1f`). Documentar el perfil de autenticación propuesto para acordarlo con Mobile. Quedan fuera cambios en Android, instalaciones, HTTPS privado, revisión de seguridad y pruebas con teléfono (S359).

## Criterios de aceptación

1. **S358 y NFR-12.** Iniciar `agm-remote` manualmente en WSL con una raíz explícita, solo en `127.0.0.1`. El arranque habitual de Desktop no abre puertos ni añade procesos o sondeos. Limitar conexiones, tamaños y tiempos según §21.1. Aplicar topes por minuto de 5 intentos de alta, 60 lecturas y 10 escrituras, con 429 y `Retry-After` al excederlos. Usar `no-store` y evitar datos privados en errores y registros.
2. **FR-129.** En `POST /v1/pairings` exigir secreto de un uso, firma, proyecto exacto y solo `read`. En `POST /v1/pairings/{pairing_id}/confirm` exigir la misma clave, prueba del desafío y aprobación local de esa alta tras cotejar huella, proyecto y permiso. Secreto y desafío caducan en hasta 60 s cada uno. Admitir un dispositivo por ejecución, en memoria, con acceso de hasta 300 s sin renovación.
3. **NFR-12 y FR-129.** Verificar cada petición según §21.2. Rechazar repeticiones de nonce. Un reintento autenticado con nonce nuevo e igual clave de idempotencia, ruta y cuerpo conserva el resultado y los plazos con el identificador de petición actual. Un cambio de operación o cuerpo devuelve 409.
4. **FR-130.** Con token y firma válidos, `GET /v1/capabilities` anuncia solo las cinco operaciones y `GET /v1/snapshot` consulta tmux una vez por lectura. Filtrar por `@agm_cwd` exacto, incluido `hex:`. Devolver identificadores opacos estables y estados sin rutas, comandos ni contenido. Usar `unknown` sin evidencia. Un listado válido sin coincidencias devuelve una lista vacía y un fallo o truncamiento devuelve 503.
5. **FR-131.** Revocar por CLI o `DELETE /v1/devices/{device_id}` del propio dispositivo. Invalidar también lecturas en curso y respuestas con credenciales. Solo se admite repetir el acuse de esa baja. Al salir se pierde toda autorización. Mantener cerradas las demás operaciones.
6. **S360.** Un temporizador de usuario independiente revisa cada cinco minutos las huellas de archivos pertinentes del contrato y cliente de Mobile. Deduplicar avisos, excluir seguimiento recíproco y evitar ejecutar código de Android o activar el transporte.

## Verificación

Probar en loopback con claves y proyectos de prueba y validar respuestas contra los esquemas de Mobile. Cubrir denegación local, firma incorrecta, caducidad, repetición, conflictos, límites, aislamiento entre raíces, actualización de sesiones, escritura rechazada, ambas vías de revocación y reinicio. Simular cambios relevantes, repetidos e irrelevantes en árboles temporales sin activar el observador de Mobile. Registrar aparte lo pendiente en la red privada.
