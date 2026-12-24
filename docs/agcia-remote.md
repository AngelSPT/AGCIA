# AGCIA Remote · Desktop y Mobile

## Espacio de trabajo 203

En **Archivo → AGCIA Remote** aparece primero el modo para compartir todos los proyectos de la ventana. Consulta el [recorrido de Desktop](manual-usuario.md#espacio-de-trabajo-del-pc) y el [encargo y protocolo de la APK](../AGCIA-REMOTE-ANDROID-203.md). La aplicación **AGCIA · Espacio de trabajo 1.0.0** (`dev.agcia.remote.workspace`, Android 11 o posterior) usa este protocolo. Se instala por separado del piloto y necesita su propio emparejamiento. El piloto sigue disponible en el modo anterior.

Desde Desktop 204, cerrar el panel principal conserva la selección del teléfono si la terminal elegida sigue abierta. La lista remota sigue el orden de Desktop y muestra las etiquetas y números de cada terminal. Si se cierra o sustituye la terminal elegida, selecciona de nuevo el destino y activa el control. La aplicación nunca debe reenviar una tecla al panel que haya recibido el foco.

El modo v2 requiere el ayudante actualizado. La identidad y el único teléfono inscrito de ese usuario residen en `~/.agcia-workspace` en WSL. El registro está ligado al origen HTTPS y al par seleccionado de Tailscale. No copies ni sincronices esa carpeta. Los archivos y terminales se consultan en la ventana en ejecución. Una ventana cerrada deja de admitir consultas. Una inscripción se mantiene hasta revocarla. Se puede efectuar una baja local desde el panel con el servicio detenido y el teléfono sin red.

Para validar en laboratorio, ejecuta `cargo build --offline --locked -p agm-helper` y `python3 -B scripts/check_remote_workspace.py` en WSL con las dependencias de prueba de Remote, incluidas cryptography, Pillow y zxing-cpp. Se usan el auxiliar real, una carpeta personal temporal y dos extremos de prueba en loopback. El script decodifica el QR, comprueba las firmas e intercambia mensajes con una interfaz simulada. Las pruebas Rust de la interfaz verifican por separado el acceso a archivos y a una PTY simulada. La validación con teléfono y Tailscale sigue pendiente. Para comprobar la selección, abre dos terminales en el mismo proyecto, selecciona la segunda en Android y cierra la primera en el PC. Verifica que sigues viendo la segunda. Cierra después la seleccionada y comprueba que el móvil deja de enviar teclas.

## Emparejar desde Desktop

Los apartados siguientes corresponden al piloto temporal v1. Elige **Usar piloto temporal de Codex** en el panel.

Con una carpeta de WSL activa, abre **Archivo → AGCIA Remote** o busca el mismo nombre en la paleta de comandos. El [manual del panel](manual-usuario.md#agcia-remote) detalla el emparejamiento. Actualiza el ayudante de la distribución con **Ayuda → Actualizar helper de WSL** al pasar de una versión sin Remote. La aplicación Android piloto se distribuye por separado.

- **Antes de activar**, conecta ambos equipos a Tailscale. El panel de Windows busca `Tailscale/tailscale.exe` en Archivos de programa y muestra los teléfonos Android conectados. Revisa la identidad del teléfono y el nombre HTTPS del PC. Habilitar MagicDNS y HTTPS o cambiar las reglas de la red se hace fuera del panel.
- **Al activar**, Desktop inicia una instancia privada de `agm-helper --remote` por WSL. Comprueba el puerto y la cabecera `Host` antes de solicitar Serve en primer plano, restringe los clientes por la IP del dispositivo elegido mediante PROXY v1 y comprueba que la ruta TLS de 443 coincide con la instancia. Una configuración existente de Serve bloquea el arranque. El panel no usa Funnel ni cambia reglas de acceso de Tailscale.
- **Durante el vínculo**, la invitación vive en memoria. El servicio contrasta la firma del dispositivo, el consentimiento local, los permisos máximos y los vencimientos. El teléfono comprueba el certificado. El panel informa del tipo de actividad sin exponer instrucciones, credenciales o comandos.
- **Al finalizar**, el panel deja de servir la ruta que abrió y cierra su propio proceso de WSL. Se conserva el diario privado de recibos de la historia 194 para recuperar envíos. Para el vínculo temporal, la siguiente sesión requiere un QR nuevo.

### Reconexión opcional de Desktop 198

La [guía para Android](../AGCIA-REMOTE-ANDROID-198.md) define las operaciones de inscripción, desafío, reconexión y seguimiento. Este perfil solo está disponible en el ayudante con el panel de Desktop. La APK 0.3.0 mantiene el flujo temporal. El [manual](manual-usuario.md#volver-sin-escanear-otro-qr) explica cómo activarlo con un cliente compatible y cómo retirar la autorización incluso sin conexión.

Con el consentimiento de los dos equipos, el ayudante guarda la identidad de firma del PC y una autorización firmada en `~/.agcia-remote-trust/` del usuario WSL. Requiere permisos 0700 en el directorio y 0600 en los archivos. Olvidar elimina la autorización y conserva la identidad del PC. Un cambio en el origen, el par, la ruta canónica, el dispositivo de almacenamiento o el inodo del proyecto puede impedir reactivar. Ante un cambio legítimo, olvida el teléfono y vuelve a emparejar.

Para probar en laboratorio usa `cargo build --offline --locked -p agm-helper` y `python3 -B scripts/check_remote_reconnect.py --wait-expiry`. Necesita el contrato del repositorio Android contiguo en modo lectura y las dependencias de las pruebas de Desktop, incluido `zxingcpp`. El ensayo utiliza un HOME temporal, un cliente firmado y Codex simulado en loopback. Sin el argumento de espera ejecuta la variante rápida con aprobación y finalización de turno.

Los apartados de consola que siguen son para desarrollo y diagnóstico. No hacen falta para usar el panel.

## Qué puede probar Mobile

El binario de diagnóstico `agm-remote` también puede ejecutarse por separado en WSL. Por defecto solo permite leer metadatos de un proyecto seleccionado en el PC. El arranque normal de la interfaz de AGCIA mantiene Remote desactivado. El perfil inicial es temporal, para un dispositivo por proceso. No modifica los agentes ni la configuración de red.

| Operación | Permiso y efecto |
| --- | --- |
| `POST /v1/pairings` | Secreto de un uso generado en el PC y firma de la clave enviada. Crea una solicitud para un proyecto y devuelve el desafío. |
| `POST /v1/pairings/{pairing_id}/confirm` | Prueba del desafío, firma del dispositivo y consentimiento previo en el PC. Devuelve la credencial temporal. |
| `GET /v1/capabilities` | Token y firma. Solo se deben ofrecer al usuario funciones declaradas compatibles. |
| `GET /v1/snapshot` | Token y firma. Devuelve el proyecto autorizado y las sesiones coincidentes del servidor tmux de AGCIA. |
| `DELETE /v1/devices/{device_id}` | Token y firma del propio dispositivo. Revoca su acceso. |

La instantánea identifica sesiones por valores opacos. El estado `unknown` indica que tmux acredita su existencia pero no confirma el estado del turno. No debe interpretarse como una finalización. Sin coincidencias se obtiene una colección vacía. Si falla la consulta se devuelve un error. En el perfil de lectura quedan cerrados el historial, Git, eventos, instrucciones, aprobaciones y renovación.

## Prueba en un PC de desarrollo

Usa una carpeta de ensayo de WSL y un servidor tmux de prueba. Desde el repositorio Desktop compila con `cargo build --locked -p agm-remote`. Ejecuta en primer plano desde una consola privada.

```bash
target/debug/agm-remote --project /ruta/absoluta/de/prueba --socket nombre-de-prueba --port 0
```

1. El PC indica la dirección de loopback con puerto asignado por el sistema, `project_id` y `secret`. El secreto vence a los 60 s. Evita guardar la salida de esta consola o compartir capturas. Para una nueva alta, reinicia el proceso.
2. En el cliente genera una clave P-256 para el dispositivo. Envía el alta con el ID recibido y permiso único `read`. El desafío tiene hasta 60 s de validez.
3. Compara la huella de la clave que muestra el cliente con la del PC y verifica la carpeta y el permiso. En la consola local usa `approve ID`, sustituyendo ID por el identificador de esa petición. Si no reconoces el dispositivo, usa `revoke` o `quit`.
4. Envía la confirmación. Cada lectura exige el token de acceso, válido hasta cinco minutos, y una firma nueva. `revoke` retira el acceso desde el PC. `quit` cierra el servicio. El siguiente proceso no reutiliza credenciales.

Los teléfonos no deben intentar conectar a su propio `127.0.0.1`. El salto local se reserva al PC. En cada instalación comprueba el origen HTTPS exacto a través de [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve), la política de red privada y la revisión de seguridad con el cliente real. Nunca enviar el secreto a una dirección HTTP remota ni seguir redirecciones. Esta entrega no configura Tailscale ni publica un puerto.

## Preparar el puerto para S4c

Desde una terminal privada de WSL, usa una carpeta de ensayo existente y un nombre de servidor tmux de prueba. Sustituye el origen de ejemplo por el nombre HTTPS previsto para el PC. El modo de espera permite comprobar el puerto antes de gastar los 60 segundos que tendrás para escanear.

```bash
target/debug/agm-remote --project /ruta/absoluta/de/prueba --socket nombre-de-prueba \
  --origin https://pc-prueba.red-prueba.ts.net --defer-qr
```

1. La consola muestra la URL de loopback, el origen y `deferred`. Conserva esa consola abierta. En esta fase aún no hay secreto, QR ni acceso a metadatos.
2. Comprueba en Windows que el puerto indicado llega al auxiliar de WSL. Mientras espera, una consulta a `GET /v1/capabilities` con el nombre correcto en `Host` devuelve **503**. Un nombre distinto devuelve **403**. Si la conexión recién abierta falla, espera un instante y vuelve a comprobar el puerto. Consulta la [guía de red de WSL](https://learn.microsoft.com/en-us/windows/wsl/networking). Mantén la escucha en `127.0.0.1`.
3. En una prueba privada autorizada, valida por separado el acceso al origen, el certificado, las reglas de la red y el proxy. Cuando el piloto ya tenga el nombre HTTPS comprobado y esté listo para escanear, escribe `invite` en la consola del PC. Empieza el plazo del QR y se conserva el puerto. Continúa con el [cotejo de las dos huellas](#orden-de-verificación-en-android).
4. `revoke` antes de emitir cancela la invitación. Una segunda orden `invite` se rechaza, incluso tras la caducidad o revocación. Para repetir, sal con `quit`, inicia otro proceso y comprueba de nuevo el puerto. Sin `--defer-qr`, el modo QR inmediato conserva el comportamiento de Desktop 192.

### Ensayo del salto Windows → WSL

Con los [requisitos del laboratorio](#validar-el-contrato), ejecuta el ensayo desde WSL. El script crea su propia instancia temporal y no utiliza la consola del ejemplo anterior.

```bash
python3 -B scripts/check_remote_qr.py --windows --wait-before-invite
```

`--windows` usa `/mnt/c/Windows/System32/curl.exe` para comprobar ambos nombres en el mismo puerto de loopback, sin proxy ni redirecciones. Las peticiones de Windows no llevan secretos. Solo se reintenta un fallo de conexión al abrir el puerto. `--wait-before-invite` espera 61 s antes de emitir y comprueba que el QR aún dispone de su plazo completo. La parte HTTPS posterior se ejecuta en WSL. Estas pruebas no publican el servicio ni comprueban Tailscale Serve.

## Invitación por QR para S4b

Utiliza una consola privada interactiva de WSL con UTF-8, colores ANSI y pantalla alternativa. Se recomiendan 120 columnas y 60 filas para ver el código completo. Evita grabaciones de terminal, capturas y lectores de QR externos. La dirección de este ejemplo es ficticia. La opción `--origin` declara el destino esperado. No instala un certificado, no crea un proxy y no habilita el acceso desde Android.

```bash
target/debug/agm-remote --project /ruta/absoluta/de/prueba --socket nombre-de-prueba \
  --origin https://pc-prueba.red-prueba.ts.net
```

El operador debe obtener el [nombre HTTPS del equipo en MagicDNS](https://tailscale.com/docs/how-to/set-up-https-certificates) por un medio independiente. Esta versión admite exactamente `https://<pc>.<red>.ts.net`, con etiquetas DNS en minúsculas, sin puerto, ruta ni barra final. El binario sigue escuchando en loopback. En modo QR exige un único `Host` con el nombre exacto, sin puerto. El filtro permite detectar un destino incoherente. Un proceso local puede enviar esa cabecera y sigue obligado a autenticarse.

El QR contiene un objeto JSON UTF-8 con estos seis campos. Los valores de la última columna describen el formato.

| Campo | Tipo | Valor |
| --- | --- | --- |
| `v` | número | `1`, versión de la invitación |
| `origin` | cadena | Origen HTTPS exacto, sin `/v1` |
| `project_id` | cadena | ID opaco del único proyecto de esta ejecución |
| `server_fingerprint` | cadena | SHA-256 del texto UTF-8 de `pc_id`, en base64url sin relleno |
| `expires_at` | cadena | Vencimiento del secreto en UTC RFC 3339, máximo 60 s |
| `secret` | cadena | 32 bytes aleatorios en base64url sin relleno, solo para iniciar el alta |

El servidor asigna `pairing_id` al recibir la primera petición válida. No debe anticiparse en el QR. El proyecto y la huella son efímeros y cambian al reiniciar. La huella identifica la instancia del auxiliar, no el certificado ni una identidad permanente del PC.

### Orden de verificación en Android

1. Antes de enviar el secreto, comprobar en el teléfono la versión, el vencimiento y el origen exacto contra el nombre conocido del PC. Rechazar discrepancias, certificados no válidos para ese nombre y toda redirección. Usar la [verificación HTTPS de Android](https://developer.android.com/privacy-and-security/security-ssl). Nunca utilizar un lector que abra el contenido del QR como una URL.
2. Tras el alta con respuesta 201, cotejar `server_fingerprint` con el QR y la consola **antes de confirmar**. Si difieren, descartar el alta y revocarla en el PC. El piloto S4b compara la huella en `DesktopClient.begin(invitation)` y vuelve a comprobarla en la instantánea.
3. En el PC, cotejar la huella de la **clave del teléfono** con la que muestra el cliente, el proyecto y el permiso `read`. Usar `approve ID` solo para esa solicitud. Ante una duda, usar `revoke` o `quit`. Escanear el QR no autoriza lecturas.
4. Confirmar desde el cliente con la misma clave. Mantener las credenciales en memoria. Verificar en la APK el desbloqueo de Keystore, la revocación y el borrado al desvincular.

Antes de conectar otro teléfono comprueba el certificado real, los permisos de la red privada, que el proxy conserva el nombre exacto y que el salto hacia WSL llega al auxiliar previsto. No relajar la comprobación de `Host` si falla esa prueba. El ensayo anterior usó un auxiliar temporal. La prueba con un teléfono real desde el panel integrado sigue pendiente.

## Intercambio de S4

Usar UTF-8 y base64url sin relleno. El cliente puede obtener la clave de firma con [Android Keystore](https://developer.android.com/privacy-and-security/keystore). Para `device_public_key` enviar el punto SEC1 sin comprimir (04 hexadecimal seguido de X e Y de 32 bytes cada uno). La huella que se compara es base64url de SHA-256 de esos 65 bytes. Firmar con `SHA256withECDSA` y transportar la firma DER en base64url. Desktop utiliza [ring](https://docs.rs/ring/latest/ring/signature/index.html) para verificarla.

- Firmar las ocho líneas exactas de [arquitectura §21.2](architecture.md#212-perfil-propuesto-para-mobile-fr-129-fr-131) con LF entre líneas, sin LF final. Utilizar el cuerpo ya serializado que se va a enviar. Las peticiones sin cuerpo usan cero bytes.
- Usar un UUID nuevo como `X-Request-Id` y 16 bytes aleatorios nuevos en base64url como `X-AGCIA-Nonce`. Enviar `X-AGCIA-Signature` y, en cada escritura, `Idempotency-Key`. Reintentar con idénticos bytes, ruta y clave de idempotencia, cambiando nonce, identificador de petición y firma.
- En el alta, enviar el secreto local en `X-AGCIA-Pairing-Secret`. El cuerpo incluye `device_label`, `device_public_key`, `requested_project_ids` con el único ID y `requested_permissions` con el único valor `read`.
- En la confirmación, repetir `device_public_key`, usar `permissions_acknowledged` con el único valor `read` y añadir `proof`, la firma de los bytes UTF-8 del texto de `challenge`, sin decodificar ese texto. La credencial de la firma exterior es la cadena vacía.
- En las lecturas y la baja enviar `Authorization: Bearer <token>`. Para la firma usar el token sin el prefijo. No persistirlo en registros ni incluirlo en una URL. Respetar `Retry-After` en 429.
- Los POST utilizan `Content-Type: application/json`. Si el PC aún no ha aprobado el alta, la confirmación responde `403 forbidden`. Tras comprobar el consentimiento en la consola, volver a firmar el mismo cuerpo con la misma clave de idempotencia y nonce nuevo. No repetir automáticamente una denegación.

## Acciones de Codex en Desktop

El piloto original de lectura solo solicita `read`. Para enviar instrucciones y resolver solicitudes usa la APK independiente **AGCIA · Codex piloto** y autoriza esos permisos al crear el vínculo. Para probar las acciones sin teléfono ni credenciales, usa `scripts/check_remote_actions.py` según [Validar el contrato](#validar-el-contrato). El ensayo sustituye Codex por un proceso local y no ejecuta los comandos de ejemplo.

El perfil opcional de WSL requiere Codex CLI 0.180.0. Para iniciar el auxiliar en una consola privada con un proyecto de prueba, indica el ejecutable local de confianza por su ruta absoluta.

```bash
target/debug/agm-remote --project /ruta/absoluta/de/prueba --codex "$(command -v codex)"
```

Con el binario real, enviar instrucciones puede consumir cuota y transmitir datos al proveedor. Elige un proyecto de confianza. La opción abre un hilo efímero de [Codex App Server](https://developers.openai.com/codex/app-server/) por entrada y salida estándar después del consentimiento y la confirmación. La política inicial es `read-only` con solicitudes de permiso `on-request`. **Autorizar una ejecución puede conceder acceso fuera de ese entorno restringido.** El perfil no se conecta a las terminales abiertas. Detén el auxiliar con `quit`. Con `revoke` o la baja desde el cliente se cierra el hilo y se retira el permiso. La revocación no deshace acciones anteriores.

### Integración del cliente

1. Solicita `read` y solo los permisos adicionales necesarios. El operador del PC debe verificar el proyecto, las huellas, el identificador y todos los permisos de `permission=` antes de escribir `approve ID`. Repite la misma lista en el mismo orden al confirmar. Comprueba las capacidades del proveedor y la sesión antes de mostrar controles.
2. Usa token y firma en todas las rutas de la tabla. Firma la ruta con la consulta exacta si la hay. En cada POST usa un UUID como `Idempotency-Key` y como `idempotency_key` del cuerpo. Envía `confirmed_at` en UTC RFC 3339 tras la confirmación del usuario, con un margen de 60 segundos. Actualiza la instantánea para obtener el destino completo antes de actuar.
3. Para una decisión, muestra el comando íntegro, directorio, motivo, alcance, destino y vencimiento. Exige autenticación del usuario para enviar o decidir. Distingue el `request_id` que identifica la solicitud de Codex en el cuerpo de la decisión del identificador HTTP nuevo de cada intento.

| Ruta | Permiso | Resultado |
| --- | --- | --- |
| `POST /v1/sessions/{session_id}/instructions` | `instruction.submit` | Texto de hasta 8192 bytes UTF-8 y `target` de la instantánea. Un solo turno activo. HTTP 202 devuelve un recibo. |
| `GET /v1/receipts/{receipt_id}` | `instruction.submit` | El ID es la clave de idempotencia original. `delivered` indica que Codex aceptó el turno. `completed` requiere su evento de finalización. |
| `GET /v1/sessions/{session_id}/history?limit=1` | `read`, envío y consentimiento local para compartir | Solo la respuesta final del último turno completado del hilo actual. |
| `GET /v1/approvals?limit=50` | `approval.resolve` | Solicitudes verificables pendientes del turno actual. Usa el `next_cursor` recibido como `cursor` para la página siguiente. |
| `POST /v1/approvals/{approval_id}/resolve` | `approval.resolve` | Envía el destino, proveedor, versión e identificadores recibidos, `expected_content_hash` y `approve_once` o `deny`. Solo vale para la solicitud mostrada. |

En Android, pulsa **Actualizar sesión de Codex** y **Ver solicitudes pendientes**. Comprueba el comando, el directorio y el alcance antes de decidir. **Aprobar una vez** permite una sola ejecución. **Denegar** permite que Codex continúe cuando ofrece esa opción. Si el alcance avisa que denegar interrumpe el turno, espera a que **Consultar recibo** muestre **Rechazada** y vuelve a actualizar la sesión. Puedes enviar otra instrucción. El piloto no concede permisos para toda la sesión.

Si se pierde el acuse de envío, consulta el recibo. Ante `uncertain` o un 404, comprueba el resultado en el PC antes de iniciar otra acción. Conserva los mismos bytes y clave para cualquier reintento. Si la solicitud cambió, venció o se resolvió, actualiza el panel. Cuando el comando no se pueda verificar, cancela la prueba y revísalo localmente. Este auxiliar carece de interfaz para tomar el control del hilo desde el PC.

Los recibos de instrucciones se guardan en `~/.agcia-remote-receipts/` con permisos privados, separados por proyecto y clave pública del dispositivo. Contienen metadatos y huellas. Se limpian al reabrir ese ámbito después de 24 horas desde la última actualización. Para consultarlos tras reiniciar hace falta volver a vincular la misma clave con el mismo proyecto y permiso. Si se borró la clave del teléfono, una nueva no podrá consultarlos. Los acuses de decisiones solo se conservan durante el vínculo.

### Respuesta final opcional de Codex

En el panel, activa **Envío de instrucciones** y **Compartir respuesta final de Codex** antes de crear el vínculo. Para un ensayo por consola, añade `--share-answer` a la invocación con `--codex`. Las decisiones de comandos se autorizan por separado. Si la APK solicita solo lectura, se mantiene el perfil de metadatos.

El cliente debe comprobar `history.page` en servicio, proveedor, proyecto y sesión. Al completar el turno, solicita la ruta exacta con `?limit=1`. Valida el destino completo de `CodexAnswerPage` frente a la instantánea y coteja también `turn_id` y `generation` del mensaje. Si Codex no identifica una respuesta final, la página llega vacía. El texto puede contener datos privados. Está limitado a 65 536 bytes UTF-8 con indicador `truncated`. Se descarta al enviar otra instrucción, revocar o cerrar el vínculo. Los recibos siguen sin incluir texto.

El [encargo al agente de Android](../AGCIA-REMOTE-ANDROID.md) contiene la matriz de interoperabilidad y los pasos para continuar el piloto.

## Límites de la prueba

Cada minuto se admiten 60 lecturas y 10 escrituras. Las solicitudes de alta cuentan como escrituras y admiten como máximo 5 intentos por minuto. Los reintentos también cuentan. Los acuses de alta y confirmación se conservan en memoria durante los plazos indicados.

El proceso acepta hasta 16 conexiones HTTP/1 simultáneas, con una petición por conexión. Admite 32 cabeceras, hasta 16 KiB de cabeceras y otros 16 KiB de cuerpo. La ruta de instrucciones admite hasta 64 KiB de JSON para los caracteres escapados. Hay 3 s para las cabeceras, 3 s para el cuerpo y 10 s en total. El transporte puede cerrar la conexión o devolver un error sin JSON si la petición no llega a la aplicación. La consulta a tmux admite 2 s, 1 MiB de listado y 1024 coincidencias.

## Validar el contrato

Desde WSL con Rust, tmux y Python 3 con `cryptography`, `jsonschema` y `referencing`, ejecuta en Desktop los siguientes comandos.

```bash
cargo test --locked -p agm-remote
cargo build --locked -p agm-remote
python3 -B scripts/check_remote_contract.py
python3 -B scripts/check_remote_actions.py
python3 -B -m unittest scripts.test_watch_mobile
```

La prueba de contrato usa por defecto `../agcia-android-remote/docs/contract/contract.json`. También admite `--contract RUTA`. Genera claves de prueba y abre el binario en loopback con un servidor tmux temporal y un socket independiente. Comprueba la huella, la firma, el consentimiento, la repetición, la visibilidad de las sesiones y la revocación. Los esquemas proceden de Mobile y el firmante de prueba usa Python. La prueba no ejecuta código de Android.

Para ensayar S4b se requieren además Python 3.11 o posterior, OpenSSL, Pillow y `zxing-cpp` (probado con 3.2.2). Ejecuta `python3 -B scripts/check_remote_qr.py`. Añade `--wait-expiry` para esperar también los 60 s reales y verificar el rechazo de la invitación vencida. El ensayo decodifica los semibloques de una pseudoterminal con ZXing y utiliza un proxy local con certificado temporal. Solo el cliente de prueba confía en ese certificado. La conexión se dirige a loopback sin consultar DNS. Se verifican los rechazos de origen, certificado y huella, el consentimiento y las cinco operaciones. Este ensayo no acredita la configuración de Tailscale ni la conectividad desde el teléfono.

Para probar el canal del panel con las mismas dependencias, compila con `cargo build --locked -p agm-helper` y ejecuta `python3 -B scripts/check_remote_desktop.py`. La opción `--binary crates/agm-app/assets/helper/agm-helper` usa el ayudante empaquetado. El ensayo usa un cliente firmado, un doble de Codex, un origen de prueba y tráfico en loopback. Comprueba la lectura del QR, el consentimiento, los permisos, la recuperación de un envío sin duplicarlo y la revocación desde ambos extremos.

## Seguimiento local de Mobile

El [observador](../scripts/watch_mobile.py) se ejecuta fuera de AGCIA. El temporizador de usuario `agcia-watch-mobile.timer` de WSL conserva su copia y su estado privados en el directorio de ejecución del usuario mientras dure la sesión. El temporizador de Android `agcia-remote-watch.timer` es independiente.

Cada cinco minutos se toma una huella conjunta de los archivos pertinentes del contrato, el cliente, los manifiestos de red y las pruebas. Se ignoran los enlaces, los archivos de más de 2 MB y la sección de seguimiento inverso. Dos muestras estables distintas de la referencia permiten solicitar una revisión a este hilo con `codex queue --resume`. Se limita a una solicitud exitosa por 30 minutos. El aviso es fijo, no incluye datos de Mobile. Si Codex no puede reanudar el hilo, el mensaje puede quedar en cola. La detección por sí sola no activa el servicio.

Para ver la próxima ejecución y el último resultado, usa estos comandos.

```bash
systemctl --user list-timers agcia-watch-mobile.timer
systemctl --user show agcia-watch-mobile.service -p Result -p ExecMainStatus
journalctl --user -u agcia-watch-mobile.service -n 5 --no-pager
```

Al concluir la integración se puede detener con `systemctl --user stop agcia-watch-mobile.timer`. Si se cierra el gestor de usuario de WSL, será necesario recrear el temporizador y la referencia. Para probar una muestra sin enviar solicitudes a Codex, omite `--thread` y usa un archivo de estado separado.

```bash
python3 -I scripts/watch_mobile.py --mobile ../agcia-android-remote --state "$XDG_RUNTIME_DIR/agcia-mobile-prueba/estado.json"
```

Para recrearlo tras reiniciar WSL, revisa primero el estado de Mobile. La primera muestra se toma como referencia. Desde el hilo de Codex de Desktop, con la CLI en `~/.local/bin/codex` y el gestor de usuario de systemd activo, ejecuta en la raíz de Desktop una sola vez por sesión de WSL.

```bash
(
  set -eu
  test -n "$CODEX_THREAD_ID"
  test -x "$HOME/.local/bin/codex"
  run="$XDG_RUNTIME_DIR/agcia-watch-mobile"
  mobile="$(realpath ../agcia-android-remote)"
  test -d "$mobile/app/src/real"
  umask 077
  mkdir -m 700 "$run"
  install -m 500 scripts/watch_mobile.py "$run/watch_mobile.py"
  /usr/bin/python3 -I "$run/watch_mobile.py" --mobile "$mobile" --state "$run/state.json"
  systemd-run --user --unit=agcia-watch-mobile --on-active=10s --on-unit-inactive=5min \
    --timer-property=AccuracySec=5s --working-directory="$PWD" --property=UMask=0077 \
    --property=TimeoutStartSec=35s --property=Type=oneshot --property=NoNewPrivileges=yes \
    /usr/bin/python3 -I "$run/watch_mobile.py" --mobile "$mobile" \
    --state "$run/state.json" --thread "$CODEX_THREAD_ID"
)
```
