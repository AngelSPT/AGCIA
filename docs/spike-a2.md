# Spike A2 — decisión de permiso por stdout del hook (story 18)

**Fecha:** 2026-11-20. **`claude` probado:** 2.1.329 (Claude Code, instalación nativa, WSL2; PROJECT-STATE decía 2.1.327; el spike se hizo con la instalada, 2.1.329). Modelo de las pruebas: Haiku. Interactivo oficial sobre tmux (`-L spike18`), sin `claude -p` ni Agent SDK.

## Veredicto

| Pregunta | Resultado |
|---|---|
| Hook `PermissionRequest` con `decision.behavior = allow` por stdout | **SÍ.** La herramienta se ejecuta sin que el usuario responda; el TUI muestra «Allowed by PermissionRequest hook». |
| Ídem `deny` (con `message`) | **SÍ.** No se ejecuta; el TUI muestra «Denied by PermissionRequest hook» y Claude recibe el `message` como error de la herramienta. |
| Plan B1 (`PreToolUse` + `permissionDecision`) | **También funciona** (allow, deny, ask), pero es inferior (ver abajo). No hace falta. |
| **A2 / A8: SÍ.** Formato estable y documentado; se cierra A8. | |

## Evidencia (pruebas reales, una por caso)
Formato de salida aceptado (stdout, exit 0), en `crates/agm-core/tests/fixtures/hooks/out.*.json`:
```json
{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}
{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"..."}}}
```
| Caso | Observado |
|---|---|
| PermissionRequest allow (Write a.txt) | Fichero creado; «Wrote 1 line… Allowed by PermissionRequest hook». Sin diálogo. |
| PermissionRequest deny (Write b.txt) | Fichero NO creado; «Error: Denegado por AGCIA spike · Denied by PermissionRequest hook». Claude informa al usuario. |
| Campos desconocidos en la salida (`campoInventado`, `campoNuevo`, `decision.otro`) | **Se ignoran**; la decisión allow se aplica (c.txt creado). |
| Salida mal formada (JSON truncado), exit 0 | **Ignorada**: Claude muestra su diálogo normal (Create file / Do you want to create…). Sin error visible. |
| Sin salida y exit 0 (modo `none`) | Claude muestra su diálogo normal. |
| Hook que se cuelga (sleep 15, `timeout: 8`) | Claude **mata el hook al llegar al timeout** (sin «end» en el log; proceso desaparecido) y el diálogo normal sigue disponible; el usuario responde en el TUI. |
| **Hallazgo clave de concurrencia:** hook que tarda 4 s y luego imprime allow (timeout 8) | El **diálogo del TUI aparece de inmediato (≈0,2 s) mientras el hook sigue corriendo**; al llegar el allow a los 4 s, el diálogo se cierra solo y la herramienta se ejecuta («Allowed by PermissionRequest hook»). Es decir: el usuario puede responder en el terminal o desde la bandeja; el que llegue primero gana. Además, mientras espera se dispara `Notification` (`permission_prompt`) (~6 s tras el inicio). |
| Herramienta de solo lectura (Read dentro del cwd) | Solo `PreToolUse` (+Stop); **no hay `PermissionRequest`** (no hay permiso que pedir). |
| Bash fuera de la lista permitida | `PreToolUse`→`PermissionRequest` (con `permission_suggestions`)→`Notification permission_prompt`. |
| `PreToolUse` `permissionDecision: allow` | Write ejecutado sin diálogo y **sin `PermissionRequest`** (la decisión se toma antes). |
| `PreToolUse` `permissionDecision: deny` | No ejecutado: «Error: PreToolUse:Write hook error: spike deny» (la razón llega a Claude). |
| `PreToolUse` `permissionDecision: ask` | Se muestra el diálogo normal (y se dispara `PermissionRequest`, que aún puede decidir). |

**Latencias** (marcas de tiempo del propio hook): `PreToolUse`→`PermissionRequest` ≈ 30–40 ms; coste de arrancar y ejecutar el hook shell ≈ 4–10 ms; desde que el hook imprime allow hasta que `Stop` se emite ≈ 0,9 s (incluye la respuesta del modelo tras ejecutar); el diálogo aparece a ≈ 0,2 s del arranque del hook. Latencia de decisión añadida por Claude: no apreciable (<100 ms entre salida del hook y el «Allowed»; el límite lo pone el timeout configurado).

## Formato real de stdin (fixtures en `crates/agm-core/tests/fixtures/hooks/`)
Campos comunes: `session_id`, `transcript_path`, `cwd`, `scratchpad_dir`, `prompt_id`, `permission_mode` (`default`…), `effort{level}`, `hook_event_name`. Notar que **no todos** los eventos llevan todos (SessionStart/SessionEnd solo `session_id, transcript_path, cwd, hook_event_name` + `source`/`model` o `reason`).
- `PermissionRequest`: `tool_name`, `tool_input{…}`, `permission_suggestions[]` (`addDirectories`, `setMode`…). **No trae `tool_use_id`** (sí lo trae `PreToolUse`; la correlación PreToolUse→PermissionRequest ha de hacerse por `session_id`+`tool_name`+`tool_input`).
- `PreToolUse`: `tool_name`, `tool_input`, `tool_use_id`.
- `Notification`: `message`, `notification_type` (`permission_prompt` visto; idle/input a confirmar en la story 26).
- `Stop`: `stop_hook_active`, `last_assistant_message`, `background_tasks[]`, `session_crons[]`.
- `UserPromptSubmit`: `prompt`. `SessionStart`: `source`, `model`. `SessionEnd`: `reason`.
El adaptador debe usar `serde(default)` + `flatten` a `extra` (Claude añade campos entre versiones: ya difieren respecto a docs antiguas). El `claude` 2.1.329 trae además `scratchpad_dir` y `effort`.

## Plan para la story 30: **A2 = SÍ (bandeja completa allow/deny)**
- `agm-hook PermissionRequest` bloquea hasta `0x09 HookDecision` o 55 s; al decidir imprime la salida `hookSpecificOutput.decision.behavior` (allow/deny[+message]) y sale 0. Sin decisión/sin socket: sale 0 sin salida → Claude conserva su diálogo.
- Gracias al hallazgo de concurrencia, el diálogo del TUI y la bandeja coexisten: si el usuario responde en el terminal, el hook sigue bloqueado hasta su timeout (Claude NO lo mata al responder en el TUI: verificado en QA 18, el hook terminó solo y su salida tardía no tuvo efecto; solo se demostró la muerte por timeout): el helper debe tolerar `SIGTERM`/socket cerrado y marcar la petición como resuelta por el terminal (un `PreToolUse`/`PostToolUse` posterior o `Stop` limpia `pending`, como en §8.2). Verificar en la story 26/30 si Claude mata el hook al responder en el TUI (no probado aquí; el caso timeout sí).
- `timeout` del hook en settings = 60 (>55 s del helper) como en §8.2; con salida tras el timeout, Claude ya habrá mostrado/mantenido su diálogo.
- B1 queda como respaldo técnico válido (funciona en 2.1.329) pero no es necesario; B2 no se necesita. Si un cambio futuro de Claude rompiera el formato, el adaptador (`agm-core::claude`) y el test de contrato con estas muestras lo detectan (R7).
- `permission_suggestions` se puede ignorar en v1 (solo allow/deny una vez). `decision.updatedPermissions` (reglas persistentes) no probado: fuera de v1.

## Aislamiento (R10) y método
- Configuración de prueba: `CLAUDE_CONFIG_DIR=/tmp/spike18/home` con su propio `settings.json` (hooks de spike) y `.claude.json`. La autenticación se resolvió con un **symlink** `/tmp/spike18/home/.credentials.json → ~/.claude/.credentials.json` (no se copió ninguna credencial); no hay otra escritura en `~/.claude`. Se limpiaron las variables `CLAUDE_*` heredadas del proceso padre al lanzar. `--settings` no hizo falta. Proyecto de prueba `/tmp/spike18/proj`, tmux `-L spike18` (no se tocaron `agm` ni `alicia`), modo de permisos `default`, Haiku, prompts triviales; sesiones terminadas al acabar.
- Hash de `~/.claude/settings.json`: antes `55129b90f47d4785834104f03dbbaa41684773220539a363c965f9d9553b4102`, después `55129b90f47d4785834104f03dbbaa41684773220539a363c965f9d9553b4102` (idéntico; el real no tenía hooks).
- Reproducir: `spike/a2/README.md`.

## Riesgos / pendientes
1. No probado: usuario responde en el TUI mientras el hook de PermissionRequest sigue bloqueado (comportamiento del proceso hook: ¿SIGTERM?). Afecta a la limpieza en story 30; el helper debe ser robusto ante socket/proceso cancelado.
2. `Notification` idle/input y `StopFailure` no se provocaron; capturar fixtures en la story 26.
3. El formato depende de la versión (2.1.329 hoy; el modo por defecto ya es «auto mode» según config nueva: en auto mode puede no haber `PermissionRequest` para tools que Claude auto-aprueba). Registrar la versión en el log y mantener el test de contrato.
4. Hooks activos en una sesión de usuario real con `permission_mode` `auto`/`acceptEdits`/`bypassPermissions` no generan `PermissionRequest`: el panel no mostrará pendientes en esos modos (esperado).
