# AGCIA Remote · Volver sin QR y seguir un turno largo

## Encargo al agente de Android

Trabaja en el repositorio existente `agcia-android-remote`. Lee primero su estado y sus instrucciones. Continúa el ciclo BMAD desde el piloto 0.3.0 y el trabajo de simulación de S4j. Conserva lo ya aprobado. Implementa en el cliente real la extensión de Desktop 198, actualiza el contrato y sus pruebas en Android y entrega una APK piloto de actualización con informe de QA. Limita los cambios a Android. Para el laboratorio usa claves de prueba, HTTPS privado local y Codex simulado. Deja la instalación, los dispositivos, Tailscale real y la prueba con el usuario para una autorización aparte.

El objetivo es enviar una instrucción, bloquear el teléfono y recibir un aviso discreto cuando Codex termine o pida permiso. Al tocarlo quiero desbloquear AGCIA, confirmar el contexto y volver al mismo hilo si sigue abierto. Quiero poder revocar el teléfono en cualquier momento desde el PC.

## 1. Recordar el teléfono

- Conserva el paquete `dev.agcia.remote.pilot.codex`, la compatibilidad de firma y el flujo temporal. La instalación de Desktop puede ir por detrás del repositorio. Con 197 o sin capacidades nuevas conserva el límite anterior y oculta las acciones incompatibles.
- En Desktop 198 el usuario marca **Envío de instrucciones** y **Recordar teléfono hasta 8 h** antes del QR. Completa el emparejamiento habitual por HTTPS privado con comprobación de origen y huellas. En Android ofrece una segunda aceptación explícita si `GET /v1/capabilities` devuelve `capabilities["trust.enroll"].supported == true`. Muestra PC, proyecto, permisos concedidos, respuesta final opcional, plazo y cómo revocar. Si se rechaza, sigue la sesión temporal.
- Con la clave interactiva y el bearer vigente envía `POST /v1/trust/enroll`. Cuerpo de ejemplo para un vínculo con decisiones y sin lectura del resultado final

```json
{
  "device_id": "<device_id actual>",
  "project_id": "<project_id actual>",
  "permissions": ["read", "instruction.submit", "approval.resolve"],
  "share_answer": false,
  "remember_seconds": 28800
}
```

Copia exactamente `granted_permissions` en el orden concedido y el proyecto autorizado. Usa el valor efectivo de `history.page.supported` para `share_answer`, falso si está ausente. La respuesta contiene `enrollment_id`, `server_public_key`, `expires_at` y `request_id`. Tras el alta aparecen `trust.resume` y `turn.watch` como compatibles. No hay renovación automática.

Fija la clave pública de firma del PC recibida por este canal ya validado. Es distinta de la huella de la invitación. Conserva protegidos el identificador de alta, origen exacto, clave fijada, referencia a la clave interactiva, contexto, permisos y vencimiento. Conserva la clave privada interactiva en Android Keystore con el requisito de autenticación existente. Evita copias de seguridad, trazas o persistencia de QR, tokens interactivos, desafíos, comandos o respuestas. Si se pierde la respuesta del alta, evita repetirla en bucle. Indica cómo olvidar en Desktop y volver a emparejar.

## 2. Volver tras desbloquear

1. Desde el teléfono recordado y por acción del usuario, desbloquea la clave interactiva. Firma `POST /v1/trust/challenge` sin Authorization ni secreto de QR. Envía solo `enrollment_id`, `permissions` y `share_answer` con los valores del alta. No exijas acceso previo al endpoint de capacidades una vez vencido el token.
2. Recibes `challenge` y `signature`. Verifica la firma del PC con la clave fijada sobre los bytes ASCII de la cadena `challenge` tal como llegó. Luego decodifica esa cadena desde base64url a JSON UTF-8. Exige `v=1`, `purpose="agcia.remote.resume"`, `enrollment_id`, `server_public_key`, `origin`, `permissions`, `share_answer` y `device_fingerprint` coincidentes. La huella es el SHA-256 de la clave pública SEC1 del teléfono en base64url. Comprueba `client_nonce` contra el nonce de la petición, el nonce nuevo del servidor en `nonce`, `pc_id`, `project_id` y `expires_at`. El plazo máximo es 60 s, acotado por el vencimiento del alta. Rechaza identidades cambiadas. Nunca aprendas una clave nueva desde el desafío.
3. Con presencia del usuario firma la misma cadena ASCII y envía `POST /v1/trust/resume` sin Authorization, con `enrollment_id`, `challenge` y la firma del móvil en `proof`. La firma exterior lleva un nonce nuevo. Solo sirve el último desafío y una vez. Si se pierde la respuesta, solicita otro desafío por decisión del usuario.
4. Valida `device_id`, `access_token`, `expires_at`, `granted_project_ids` y `granted_permissions` como en la confirmación del QR. El acceso sustituye al anterior y dura hasta 300 s. Actualiza capacidades e instantánea y comprueba sus identificadores contra el desafío firmado antes de permitir acciones. Al reiniciar el ayudante cambian los identificadores de instancia y se abre otro hilo. Descarta destinos, aprobaciones y resultados obsoletos. Nunca repitas automáticamente una instrucción.
5. Mientras Remote permanezca abierto se conserva el hilo. Si el PC lo cerró, indica que debe elegir el mismo teléfono, proyecto, origen y permisos y pulsar **Reactivar sin QR**. La autorización original sigue venciendo a la misma hora. Para revocar usa el `device_id` actual y `DELETE /v1/devices/{device_id}` con acceso interactivo. Distingue borrar datos locales de una baja confirmada en Desktop.

## 3. Seguir solo el estado

- Tras obtener la instantánea del turno ya iniciado, ofrece **Seguir este turno** con consentimiento explícito si `turn.watch` está disponible. Genera una segunda clave P-256 temporal, exclusiva para el seguimiento. La clave de acciones mantiene su protección y su ventana actual. Si Android no permite seguimiento, explica el límite y conserva el modo manual.
- Firma `POST /v1/watch` con el acceso interactivo. Envía `target` exacto de la instantánea actual con `pc_id`, `project_id`, `provider`, `session_id`, `generation` y `turn_id`, más `watch_public_key` y `proof`. Para esta prueba firma con la segunda clave los bytes ASCII de `AGCIA-WATCH-1`, un LF y el valor de `X-AGCIA-Nonce` de este POST, sin LF final. Solo se aceptan turnos en curso o esperando permiso.
- Recibes `watch_token` y `expires_at`. Dura como máximo dos horas y queda limitado por el alta. Solo existe un seguimiento a la vez. El siguiente sustituye al anterior. Conserva la credencial en memoria y elimina la clave al terminar. No reactives tras reiniciar el teléfono.
- Utiliza exclusivamente la segunda clave y ese bearer en `GET /v1/watch` y `DELETE /v1/watch`, sin cuerpo. El GET solo trae `status` y `request_id`. Continúa con `working` o `awaiting_permission`. Avisa una vez por transición. El primer resultado terminal, sea `completed`, `error` o `awaiting_input`, consume el seguimiento. El DELETE devuelve `stopped=true` y `request_id`. Un cambio de turno lo invalida.
- Usa un servicio visible con acción de detener y avisos genéricos, sin texto privado en pantalla bloqueada. Empieza con consultas cada 5 s, espácialas a 15 s para trabajos largos y aplica espera progresiva ante desconexiones. Respeta `Retry-After`. No confundas la pérdida de red con una finalización. Al tocar el aviso exige desbloqueo, recupera el estado interactivo y verifica el turno antes de mostrar contenido. Evita avisos duplicados con el seguimiento de primer plano.

## Firma, errores y entrega

Todas las rutas usan el sobre AGCIA-1 del piloto. Une con LF, sin salto final, versión, método, ruta, identificador de petición, clave de idempotencia, nonce, hash del cuerpo exacto y hash de la credencial. Usa los bytes vacíos para credenciales ausentes. En GET deja vacía la línea de idempotencia y omite el encabezado. En los nuevos POST y DELETE de esta extensión genera un UUID nuevo en `Idempotency-Key`. Cada petición lleva `X-Request-Id`, `X-AGCIA-Nonce` aleatorio nuevo de 16 bytes y `X-AGCIA-Signature`. Las claves públicas usan SEC1 sin comprimir de 65 bytes, las firmas ECDSA P-256 con SHA-256 y DER, y los binarios base64url sin relleno. Los éxitos nuevos son HTTP 200 e incluyen `request_id`. Comprueba siempre la correlación.

Trata 401 como credencial inválida, 403 como autorización incompatible, 409 como conflicto de alta o destino y 410 como vencimiento o desafío consumido. Ante 429 espera. Ante 503 indica indisponibilidad. Evita reintentos automáticos de escrituras. Mantén la diferencia entre finalización, desconexión, caducidad y revocación.

Usa como referencia el [cliente de laboratorio firmado](scripts/check_remote_reconnect.py), el [sobre de firma](scripts/check_remote_contract.py), la [arquitectura §28](docs/architecture.md) y la [historia 198](docs/stories/198-reconexion.md) de Desktop. Incorpora pruebas positivas y negativas de identidad, permisos, desafío simultáneo y repetido, caducidad, cambio de turno, revocación local y remota, acceso cruzado entre claves y compatibilidad con 197. Comprueba con tiempo real un turno de más de cinco minutos y la vuelta al mismo hilo. Documenta por separado lo simulado y lo pendiente en hardware, incluida la batería, la pantalla bloqueada y la transición de Wi-Fi a datos. Entrega commits locales, ruta de APK, versión, huella del artefacto y guía de actualización. No publiques ni instales sin autorización.
