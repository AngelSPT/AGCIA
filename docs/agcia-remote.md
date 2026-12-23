# AGCIA Remote · Desktop y Mobile

Este documento coordina la historia 191 de Desktop con S4 de AGCIA Remote para Android. El plan de Mobile se encuentra en `../agcia-android-remote/docs/integracion-desktop.md` desde la raíz de Desktop. Tomamos como referencia el contrato `docs/contract/contract.json` 1.0.0 de Mobile, commit `4179d1f`. El [perfil de firma de Desktop](architecture.md#212-perfil-propuesto-para-mobile-fr-129-fr-131) completa las decisiones que faltaban en ese contrato. Se debe comprobar la interoperabilidad antes de habilitar la conexión real.

## Qué puede probar Mobile

El binario auxiliar de Desktop se ejecuta por separado en WSL. Solo tiene acceso de lectura a metadatos de un proyecto seleccionado en el PC. El arranque normal de la interfaz de AGCIA mantiene Remote desactivado. El perfil inicial es temporal, para un dispositivo por proceso. No modifica los agentes ni la configuración de red.

| Operación | Permiso y efecto |
| --- | --- |
| `POST /v1/pairings` | Secreto de un uso generado en el PC y firma de la clave enviada. Crea una solicitud para un proyecto y devuelve el desafío. |
| `POST /v1/pairings/{pairing_id}/confirm` | Prueba del desafío, firma del dispositivo y consentimiento previo en el PC. Devuelve la credencial temporal. |
| `GET /v1/capabilities` | Token y firma. Solo se deben ofrecer al usuario funciones declaradas compatibles. |
| `GET /v1/snapshot` | Token y firma. Devuelve el proyecto autorizado y las sesiones coincidentes del servidor tmux de AGCIA. |
| `DELETE /v1/devices/{device_id}` | Token y firma del propio dispositivo. Revoca su acceso. |

La instantánea identifica sesiones por valores opacos. El estado `unknown` indica que tmux acredita su existencia pero no confirma el estado del turno. No debe interpretarse como una finalización. Sin coincidencias se obtiene una colección vacía. Si falla la consulta se devuelve un error. Quedan cerrados el historial, Git, eventos, instrucciones, aprobaciones y renovación.

## Prueba en un PC de desarrollo

Usa una carpeta de ensayo de WSL y un servidor tmux de prueba. Desde el repositorio Desktop compila con `cargo build --locked -p agm-remote`. Ejecuta en primer plano desde una consola privada.

```bash
target/debug/agm-remote --project /ruta/absoluta/de/prueba --socket nombre-de-prueba --port 0
```

1. El PC indica la dirección de loopback con puerto asignado por el sistema, `project_id` y `secret`. El secreto vence a los 60 s. Evita guardar la salida de esta consola o compartir capturas. Para una nueva alta, reinicia el proceso.
2. En el cliente genera una clave P-256 para el dispositivo. Envía el alta con el ID recibido y permiso único `read`. El desafío tiene hasta 60 s de validez.
3. Compara la huella de la clave que muestra el cliente con la del PC y verifica la carpeta y el permiso. En la consola local usa `approve ID`, sustituyendo ID por el identificador de esa petición. Si no reconoces el dispositivo, usa `revoke` o `quit`.
4. Envía la confirmación. Cada lectura exige el token de acceso, válido hasta cinco minutos, y una firma nueva. `revoke` retira el acceso desde el PC. `quit` cierra el servicio. El siguiente proceso no reutiliza credenciales.

Los teléfonos no deben intentar conectar a su propio `127.0.0.1`. El salto local se reserva al PC. Para un teléfono queda pendiente probar el origen HTTPS exacto a través de [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve), la política de red privada y la revisión de seguridad con el cliente real. Nunca enviar el secreto a una dirección HTTP remota ni seguir redirecciones. Esta entrega no configura Tailscale ni publica un puerto.

## Intercambio propuesto para S4

Usar UTF-8 y base64url sin relleno. El cliente puede obtener la clave de firma con [Android Keystore](https://developer.android.com/privacy-and-security/keystore). Para `device_public_key` enviar el punto SEC1 sin comprimir (04 hexadecimal seguido de X e Y de 32 bytes cada uno). La huella que se compara es base64url de SHA-256 de esos 65 bytes. Firmar con `SHA256withECDSA` y transportar la firma DER en base64url. Desktop utiliza [ring](https://docs.rs/ring/latest/ring/signature/index.html) para verificarla.

- Firmar las ocho líneas exactas de [arquitectura §21.2](architecture.md#212-perfil-propuesto-para-mobile-fr-129-fr-131) con LF entre líneas, sin LF final. Utilizar el cuerpo ya serializado que se va a enviar. Las peticiones sin cuerpo usan cero bytes.
- Usar un UUID nuevo como `X-Request-Id` y 16 bytes aleatorios nuevos en base64url como `X-AGCIA-Nonce`. Enviar `X-AGCIA-Signature` y, en cada escritura, `Idempotency-Key`. Reintentar con idénticos bytes, ruta y clave de idempotencia, cambiando nonce, identificador de petición y firma.
- En el alta, enviar el secreto local en `X-AGCIA-Pairing-Secret`. El cuerpo incluye `device_label`, `device_public_key`, `requested_project_ids` con el único ID y `requested_permissions` con el único valor `read`.
- En la confirmación, repetir `device_public_key`, usar `permissions_acknowledged` con el único valor `read` y añadir `proof`, la firma de los bytes UTF-8 del texto de `challenge`, sin decodificar ese texto. La credencial de la firma exterior es la cadena vacía.
- En las lecturas y la baja enviar `Authorization: Bearer <token>`. Para la firma usar el token sin el prefijo. No persistirlo en registros ni incluirlo en una URL. Respetar `Retry-After` en 429.
- Los POST utilizan `Content-Type: application/json`. Si el PC aún no ha aprobado el alta, la confirmación responde `403 forbidden`. Tras comprobar el consentimiento en la consola, volver a firmar el mismo cuerpo con la misma clave de idempotencia y nonce nuevo. No repetir automáticamente una denegación.

## Límites de la prueba

Cada minuto se admiten 60 lecturas y 10 escrituras. Las solicitudes de alta cuentan como escrituras y admiten como máximo 5 intentos por minuto. Los reintentos también cuentan. Los acuses de alta y confirmación se conservan en memoria durante los plazos indicados. No hay recibos duraderos de instrucciones.

El proceso acepta hasta 16 conexiones HTTP/1 simultáneas, con una petición por conexión. Admite 32 cabeceras, hasta 16 KiB de cabeceras y otros 16 KiB de cuerpo. Hay 3 s para las cabeceras, 3 s para el cuerpo y 10 s en total. El transporte puede cerrar la conexión o devolver un error sin JSON si la petición no llega a la aplicación. La consulta a tmux admite 2 s, 1 MiB de listado y 1024 coincidencias.

## Validar el contrato

Desde WSL con Rust, tmux y Python 3 con `cryptography`, `jsonschema` y `referencing`, ejecuta en Desktop los siguientes comandos.

```bash
cargo test --locked -p agm-remote
cargo build --locked -p agm-remote
python3 -B scripts/check_remote_contract.py
python3 -B -m unittest scripts.test_watch_mobile
```

La prueba de contrato usa por defecto `../agcia-android-remote/docs/contract/contract.json`. También admite `--contract RUTA`. Genera claves de prueba y abre el binario en loopback con un servidor tmux temporal y un socket independiente. Comprueba la huella, la firma, el consentimiento, la repetición, la visibilidad de las sesiones y la revocación. Los esquemas proceden de Mobile y el firmante de prueba usa Python. La prueba no ejecuta código de Android.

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
