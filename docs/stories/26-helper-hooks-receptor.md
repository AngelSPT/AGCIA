# 26 — Helper: receptor de hooks, instalador y adaptador de Claude
**Objetivo:** que los hooks de Claude lleguen a la app como tramas, sin UI y sin dañar la configuración del usuario.
**Cubre:** FR-11 (receptor de hooks), R9, R10, S34; criterio PRD v1 (2) «campo desconocido no hace fallar».
**Dependencias:** 12 (helper/protocolo); fixtures de la 18 (si ya existen; si no, muestras sintéticas y se revalida). Hito v1-03; en paralelo con la 25.
**Alcance — incluye:**
- `agm-helper hook <evento>` (= `agm-hook`): lee JSON por stdin y lo envía por el socket Unix `$XDG_RUNTIME_DIR/agm/hook.sock` (socket 0600, directorio 0700); sin socket o app cerrada sale 0 al instante y sin salida; solo `PermissionRequest` espera `0x09 HookDecision{seq}` (55 s) y expira sin decisión.
- Tramas `0x88 HookEvent` y `0x09 HookDecision` en `agm-proto` (aditivas, `proto` sigue en 1; test de no duplicados e ida y vuelta); `HelloOk.features` añade `"hooks"`; un único receptor por socket (segunda instancia avisa, S34).
- `install-hooks` / `uninstall-hooks`: mezcla idempotente con marca `agm-managed` en `~/.claude/settings.json`, copia `.bak`, `timeout` 60 s, sin tocar hooks del usuario ni `statusLine`. **Todas las pruebas se hacen sobre una copia o un `HOME` de prueba**, nunca sobre el real.
- `agm-core::claude` (único módulo que conoce formatos): `serde` con `#[serde(default)]` + `flatten`; evento/campo desconocido se registra y se ignora; versión de `claude` registrada en el log; test de contrato con muestras reales de 2.1.329 y con campos inventados.
- Todo proceso lanzado por el helper usa `exec` directo; casos nuevos en `tests/wsl_hostile.rs` para rutas/`cwd` hostiles en eventos.
**No incluye:** UI; modelo de estado (28); lógica de decisión de la bandeja (30); git/agents (27).
**Criterios de aceptación**
- Given un `settings.json` con hooks del usuario, When ejecuto `install-hooks` dos veces, Then queda un solo bloque `agm-managed`, los hooks del usuario intactos y existe `.bak`; `uninstall-hooks` restaura el contenido original (hash igual).
- Given `settings.json` hostil (vacío, JSON inválido, `hooks` con tipo inesperado, symlink, solo lectura), Then el instalador no lo corrompe, falla con mensaje claro y deja el original.
- Given un evento con campos desconocidos, When llega, Then se entrega como `HookEvent` con `raw` íntegro y la app no falla.
- Given la app cerrada, When `claude` dispara un hook, Then el comando termina en < 100 ms sin salida y `claude` sigue normal.
- Given `PermissionRequest` sin decisión, Then a los 55 s el comando sale 0 sin salida.
**Cómo verificar:** tests del helper (`AGM_REQUIRE_HELPER=1`); pruebas del instalador sobre un `HOME` temporal; `cargo test --test wsl_hostile`; `~/.claude/settings.json` real con hash igual al terminar.
**Riesgos del spike A2 (QA 18) que esta story debe cubrir:** `PermissionRequest` no trae `tool_use_id` (correlacionar por `session_id`+`tool_name`+`tool_input`); el hook NO se cancela cuando el usuario responde en el TUI (limpiar la petición pendiente por `PreToolUse`/`PostToolUse`/`Stop`, no por cancelación, y tolerar salida tardía sin efecto); los modos `auto`/`acceptEdits`/`bypassPermissions` y las herramientas de solo lectura no generan `PermissionRequest`; el diálogo del TUI está visible desde el inicio (≈0,2 s), así que el criterio es «la bandeja y el terminal coexisten y gana el primero», no «a los 55 s aparece el prompt». Muestras reales de Claude Code 2.1.329 en `crates/agm-core/tests/fixtures/hooks/`; faltan (capturar en la 26) `Notification` idle/input, `StopFailure`, `PostToolUse` y `PermissionRequest` de Edit/WebFetch y con otros `permission_mode`.
**Notas de arquitectura:** §8.2 (recorrido, adaptador aislado), §4 (tramas), R9, R10.
