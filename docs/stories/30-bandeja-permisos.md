# 30 — Bandeja de permisos
**Objetivo:** ver y resolver permisos pendientes desde el panel según el veredicto A2 de la story 18.
**Cubre:** FR-13, R7; criterio PRD v1 (2).
**Dependencias:** 29, 18 (veredicto A2). Hito v1-05.
**Alcance — incluye:**
- Si A2 = Sí: `Command::Decide` → `0x09 HookDecision{seq, allow|deny}`; el hook imprime la decisión en el formato verificado en la 18; el estado limpia `pending` al aplicarse.
- Si A2 = No: plan B1 (decisión vía `PreToolUse` solo para herramientas, documentando lo no cubierto) o B2 (notificación + botón «ir al terminal» que enfoca el panel de la sesión). La story implementa el plan que declare `docs/spike-a2.md`.
- UI de bandeja con tokens: herramienta, comando/ruta resumidos y truncados, antigüedad absoluta; tras expirar (55 s) la petición pasa a «responder en el terminal».
- Texto de la petición mostrado como texto plano; nunca se interpola en comandos (casos en `tests/wsl_hostile.rs` si algo llega a tmux/wsl).
**No incluye:** pulsar teclas en tmux (descartado); coste/tokens.
**Criterios de aceptación**
- Given plan A2 = Sí, When pulso allow, Then la herramienta se ejecuta sin prompt en `claude` y la tarjeta vuelve a Working; con deny, la herramienta se rechaza.
- Given una petición pendiente, When el usuario responde en el terminal, Then la bandeja la retira (por `PreToolUse`/`PostToolUse`/`Stop`) y la salida tardía del hook no tiene efecto; Given 55 s sin respuesta, Then el hook sale sin decisión y la bandeja muestra «responder en el terminal».
- Given plan B2, Then «ir al terminal» enfoca el panel correcto en < 300 ms.
- Given una petición con comandos hostiles en el texto, Then se muestra sin ejecutarse.
**Cómo verificar:** prueba manual con `claude` real (allow, deny, expiración); test unitario de `Decide`/`pending`; capturas de la bandeja.
**Riesgos del spike A2 (QA 18) que esta story debe cubrir:** `PermissionRequest` no trae `tool_use_id` (correlacionar por `session_id`+`tool_name`+`tool_input`); el hook NO se cancela cuando el usuario responde en el TUI (limpiar la petición pendiente por `PreToolUse`/`PostToolUse`/`Stop`, no por cancelación, y tolerar salida tardía sin efecto); los modos `auto`/`acceptEdits`/`bypassPermissions` y las herramientas de solo lectura no generan `PermissionRequest`; el diálogo del TUI está visible desde el inicio (≈0,2 s), así que el criterio es «la bandeja y el terminal coexisten y gana el primero», no «a los 55 s aparece el prompt». Muestras reales de Claude Code 2.1.329 en `crates/agm-core/tests/fixtures/hooks/`; faltan (capturar en la 26) `Notification` idle/input, `StopFailure`, `PostToolUse` y `PermissionRequest` de Edit/WebFetch y con otros `permission_mode`.
**Notas de arquitectura:** §8.2 (veredicto A2, B1/B2), R7, R9.
