# 197 · Respuesta final de Codex para Android

Como operador quiero poder leer desde Android el resultado del último turno de mi hilo temporal sin exponer otras conversaciones.

Referencias al [PRD §16](../prd.md) y a la [arquitectura §27](../architecture.md).

1. **FR-143.** Optar por compartir texto en Desktop o en la consola de pruebas. Ver el alcance antes de aprobar. Sin consentimiento o sin permiso de envío, omitir la capacidad e impedir el acceso.
2. **FR-144.** Verificar la lectura firmada de dos turnos con Codex simulado y validar el destino de cada mensaje. Cubrir ausencia de respuesta, turno anterior, generación distinta, consulta alterada y sesión ajena.
3. **NFR-18.** Limitar el resultado a 65 536 bytes UTF-8, descartar contenido intermedio y borrar al cambiar de turno, revocar, vencer o cerrar. Preservar recibos sin texto.
4. Entregar [instrucciones para el agente Android](../../AGCIA-REMOTE-ANDROID.md) con secuencia BMAD, criterios de QA y dependencias de Desktop sin modificar el proyecto móvil.
