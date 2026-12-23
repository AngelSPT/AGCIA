# AGCIA Remote para Android · Continuar desde el piloto de Codex

> **Encargo al agente Android**
>
> Trabaja en el repositorio existente `agcia-android-remote`. Lee primero su `PROJECT-STATE.md`, sigue su `AGENTS.md` y continúa con BMAD desde la primera historia pendiente de este documento. Conserva las modificaciones en curso y las historias aprobadas. Trabaja en español. Entrega una APK piloto comprobada, su informe de QA y las instrucciones de actualización.

## Objetivo de uso

Quiero salir de casa, enviar una instrucción a Codex desde mi Android, cambiar de aplicación y saber cuándo debo volver. Al tocar un aviso quiero desbloquear AGCIA, comprobar en qué PC y proyecto estoy, revisar un comando o leer el resultado. Si pierdo la conexión, necesito saber qué se entregó sin repetir una orden.

La aplicación seguirá siendo nativa y se conectará por HTTPS privado mediante Tailscale. Los agentes se ejecutan en el PC. Conserva el funcionamiento sin servidor público, dominio propio ni despliegue web.

## Punto de partida · 23 de diciembre de 2026

- **Android S4d.2** ya permite enviar, recuperar recibos, decidir y revocar. El usuario verificó ese flujo con Codex real. Conserva el paquete `dev.agcia.remote.pilot.codex`, la separación de variantes y la firma compatible cuando esté disponible. Si la firma no coincide, explica las alternativas antes de reemplazar nada.
- **Android S4e** figura aprobada en laboratorio. Reutiliza el seguimiento en primer plano, los avisos de aprobación, el lector opcional de respuestas, las fuentes, el icono y los cuatro temas existentes. El fallo de mensajes antiguos se corrigió en Kotlin y en el validador Python. Mantén los dos casos negativos de turno y generación aunque el JSON sea válido. Si el estado local es más reciente, continúa desde él.
- **Desktop 196 y 197** incorporan el panel en **Archivo → AGCIA Remote** y el permiso opcional **Compartir respuesta final de Codex**. Comprueba las capacidades de la instancia conectada. La versión instalada puede ser anterior al código del repositorio.
- Revisa en Android `docs/prd.md`, `docs/architecture.md`, `docs/stories/plan.md`, `docs/qa.md`, `docs/integracion-desktop.md`, `docs/contract/`, `DesktopClient.kt` y `ActionPanel.kt`. Si está disponible, consulta en Desktop `docs/agcia-remote.md` y `docs/architecture.md` §27. Modifica únicamente Android. Registra allí las dependencias del equipo de Desktop.

## Orden de entrega

Usa el ciclo BMAD del proyecto para actualizar requisitos, amenazas y arquitectura, dividir el trabajo en historias breves, implementar y comprobar cada una. Los nombres posteriores a S4f son propuestas. Respeta la numeración y los controles de QA locales. Si se está trabajando en una historia, coordina sus cambios antes de abrir otra.

### 1. S4f · Cambiar de app y volver con seguridad

1. Mantén el piloto accesible desde Recientes. Oculta su contenido en miniaturas y al abandonar la pantalla. Al volver solicita desbloqueo según la política de seguridad y revalida vínculo, destino y vencimiento antes de mostrar información o permitir acciones.
2. Ofrece **Seguir este turno** como opción voluntaria, limitada al trabajo actual y con una acción visible para detener el seguimiento. Explica la diferencia entre detener los avisos y revocar el acceso al PC. Documenta el mecanismo compatible con las versiones Android admitidas y su coste en batería. Si el sistema no permite mantenerlo, indica que el seguimiento está pausado y actualiza al volver.
3. Avisa de una aprobación pendiente, fin de turno o error con texto genérico. Deduplica por vínculo, sesión, generación, turno y solicitud o transición. Al tocar el aviso abre el destino protegido y consulta su estado actual. Nunca ejecutes una decisión desde una notificación. Si el usuario rechaza los avisos, conserva el flujo dentro de la app.
4. Reutiliza una sola consulta de estado por ciclo. Evita observadores duplicados al rotar, navegar o volver a primer plano. Mientras el turno está activo, prueba un intervalo inicial de 5 s y mide las peticiones reales. Desktop admite 60 lecturas y 10 escrituras por minuto en total. Respeta `Retry-After`, aumenta la espera ante fallos y detén el sondeo al terminar, revocar, vencer o cerrar el seguimiento.
5. Comprueba cambio de app, pantalla bloqueada, rotación, pérdida de red, muerte del proceso y vuelta desde un aviso antiguo. Conservar una tarjeta en Recientes no garantiza que el proceso siga vivo. Si falta una credencial válida, vuelve a pedir emparejamiento. Conserva solo los metadatos protegidos necesarios para recuperar un recibo.

**Criterio de aceptación** — Tras enviar una única vez, salir, volver desde el aviso y desbloquear, aparece el estado vigente sin exponer el contenido en Recientes, repetir el envío ni duplicar observadores o avisos.

### 2. Conversación y navegación de uso diario

Construye sobre las pantallas actuales. Prioriza el flujo de una mano, el contraste, el texto ampliado, TalkBack, el teclado y el modo oscuro. Evita que los datos técnicos del alta ocupen la pantalla de trabajo después de conectar.

| Sección | Qué debe poder hacer el usuario |
| --- | --- |
| Inicio | Identificar PC, proyecto y conexión, ver el tiempo restante, última sincronización y acción pendiente. Diferenciar trabajando, permiso pendiente, terminado, error y sin conexión. |
| Conversaciones | Ver la instrucción enviada durante el vínculo, su entrega, el turno y la última respuesta disponible. Revisar texto, PC, proyecto y sesión antes de enviar. Diferenciar respuesta ausente, recortada y lectura no autorizada. |
| Aprobaciones | Ver comando íntegro, directorio, motivo, alcance, riesgo y vencimiento. Ofrecer aprobar una vez o denegar con autenticación y datos vigentes. Indicar cuándo denegar interrumpe el turno. Si la solicitud cambió, actualizarla antes de decidir. |
| Ajustes | Administrar conexión, desbloqueo, avisos, tema y revocación. Indicar qué se borra localmente y qué acceso se retira en el PC. |

El perfil actual ofrece un proyecto y un hilo temporal dedicado por vínculo. El texto de la conversación se mantiene en memoria. No prometas historial completo, control de terminales existentes ni recuperación de texto después de volver a emparejar. No mezcles datos de demostración con sesiones reales.

### 3. Verificar con Desktop 197 la respuesta de Codex

Prueba esta integración en cuanto haya un binario de laboratorio compatible. Puede avanzar en paralelo al diseño visual.

- El operador habilita **Envío de instrucciones** y **Compartir respuesta final de Codex** antes del alta. La opción de decisiones es independiente. Android solicita `read` e `instruction.submit`. Añade `approval.resolve` solo si el usuario quiere decidir. No inventes un permiso adicional.
- Exige `history.page.supported=true` en servicio, proveedor Codex 0.180.0, proyecto y sesión. Tras una instantánea con estado `completed`, consulta `GET /v1/sessions/{session_id}/history?limit=1`. Firma la ruta con la consulta exacta. Usa el cliente existente del contrato 1.0.0 y comprueba la correlación. Evita descargar repetidamente una respuesta ya recibida.
- Compara el `target` completo con la instantánea actual, incluidos `pc_id`, `project_id`, `provider`, `session_id`, `generation` y `turn_id`. Comprueba también turno y generación del propio mensaje. Descarta una respuesta tardía si el destino cambió durante la lectura.
- `CodexAnswerPage` devuelve cero o un `assistant_message`, con `page.limit=1` y `next_cursor=null`. El máximo es 65 536 bytes UTF-8. Señala `truncated=true`. Una página vacía, una capacidad ausente o un recibo completado sin texto deben dejar la conversación sin respuesta atribuida a ese turno. Elimina el texto anterior al cambiar de turno, cerrar, caducar o revocar.
- Si se pierde el acuse, consulta el recibo con la clave de idempotencia original. Un error o un 404 no demuestra que la instrucción no se ejecutó. Bloquea el reenvío automático y ofrece recuperar o revisar en el PC.

**Ensayo de interoperabilidad** — Amplía el laboratorio HTTPS de `DesktopQrHttpsTest` con un doble local de Codex, directorio temporal y claves sintéticas. Para habilitar la lectura en el auxiliar de pruebas se añade `--share-answer` junto a `--codex` apuntando al doble. Haz una segunda pasada sin esa opción. El doble debe emitir `item/completed` con `agentMessage`, fase `final_answer`, hilo y turno correctos, seguido de `turn/completed` con estado `completed`. Prueba dos textos distintos, un tercer turno vacío, un mensaje de otro turno, otra generación, página ajena, recorte multibyte y revocación. Comprueba que la ausencia de capacidad mantiene operativos el envío y los recibos.

### 4. Reconexión desde fuera de casa · Diseño coordinado

El QR dura hasta 60 s y el vínculo actual hasta 5 minutos. Cerrar el panel de Desktop o cambiar de proyecto corta el acceso. **La biometría del teléfono por sí sola no renueva el vínculo.** Mantén la recuperación de recibos con la misma clave y nuevo consentimiento cuando proceda.

Prepara en `docs/integracion-desktop.md` una propuesta separada para recordar voluntariamente el teléfono. Incluye consentimiento inicial en PC, identidad estable del equipo, clave protegida por Android Keystore, desafío nuevo, caducidad y rotación de credenciales breves, permisos por proyecto, revocación desde ambos extremos y recuperación ante pérdida del móvil. Define qué ocurre al reiniciar Desktop y cómo detener el acceso. Acordar con Desktop contrato, capacidades, amenazas y pruebas antes de habilitarlo. Mientras tanto usa un simulador aislado. No prolongues tokens ni guardes el QR.

Deja para la siguiente fase varios proyectos, lectura de archivos y diferencias Git, y otros agentes. Cada función requiere autorización y soporte anunciado por Desktop.

## Comprobaciones y entrega

- Ejecuta las pruebas locales de contrato, JVM y lint de las variantes `demo`, `real` y `pilot`. Verifica la separación de permisos y la compilación de la APK. Usa las tareas vigentes del README de Android. Activa `-PdesktopInterop=true` en el ensayo con Desktop local y documenta la versión probada.
- Mide latencia de avisos, lecturas por minuto y actividad en reposo. Verifica que no se guardan respuestas, instrucciones, comandos, rutas privadas, tokens o secretos de emparejamiento en registros, notificaciones, copias o informes. Trata el texto recibido como contenido no confiable.
- Actualiza estado, QA y guía de conexión. Entrega el hash local, ruta y SHA-256 de la APK piloto, compatibilidad de firma, instrucciones para actualizar conservando el piloto anterior y un guion de prueba manual. Distingue pruebas simuladas de verificaciones en teléfono.
- Deja instalación en dispositivos, activación de acceso real y publicación para una autorización expresa. No hagas push.
