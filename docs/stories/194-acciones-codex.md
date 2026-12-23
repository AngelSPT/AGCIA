# 194 · Instrucciones y aprobaciones de Codex desde AGCIA Remote

Como operador quiero enviar una instrucción a una sesión concreta y decidir sobre un comando desde un cliente vinculado. Necesito poder comprobar qué ocurrió si pierdo la conexión.

Referencias — [PRD §13](../prd.md), [Arquitectura §24](../architecture.md). El cliente Android se desarrolla por separado.

## Criterios de aceptación

1. FR-136. Conservar el piloto de lectura. Solo con `--codex`, permisos solicitados, consentimiento del PC y confirmación firmada coincidente se abre una sesión dedicada. Verificar que cada permiso protege sus operaciones, incluida la consulta. Revocar o caducar el acceso cierra la sesión.
2. FR-137. Enviar texto de hasta 8192 bytes al destino vigente por App Server. Recuperar por clave el recibo durante al menos 24 horas para el mismo proyecto y clave pública, incluso tras reiniciar y volver a vincular. Comprobar pérdida de respuesta, conflicto, estado incierto y turno completado sin reenvío.
3. FR-138. Mostrar la solicitud de comando completa y vigente. Correlacionar la decisión de un uso con el contenido, la versión y el destino. Probar aceptación, denegación, competencia entre decisiones, expiración, cambio e invalidación.
4. NFR-15. Probar en loopback con un doble por stdio y el contrato v1. Confirmar que las sesiones de tmux no reciben teclas, que se rechazan proveedores incompatibles y que los datos sensibles no llegan a registros ni errores. Mantener las regresiones 191–193.
