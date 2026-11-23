# Story 30 — evidencias del Dev (bandeja de permisos, FR-13, D5 de QA 29)

Plan: **A2 = Sí** (`docs/spike-a2.md`): la bandeja decide por stdout del hook `PermissionRequest`. Rama `worktree-agent-a79b18ce7924ddeb4`, mergeada con `qa38` (barra de título, S54). Entorno: Windows 11, exe release `--features test-hooks`, estado/socket aislados (`dev30t`), helper del worktree aislado (`AGM_HELPER_BIN=/tmp/dev30/agm-helper`, `XDG_RUNTIME_DIR=/tmp/agm-iso-*`): no se tocó `~/.claude/settings.json` ni el `hook.sock` real. El escritorio estaba ocupado: **no se inyectó entrada física**; el clic se sustituyó por el paso de guion `decide:allow|deny` (feature `test-hooks`, mismo camino `decide_pending` que el botón) y las capturas son `PrintWindow`.

## Qué hay (resumen del código)
- `panel.rs`: `Pending{seq, gen, expired}`; caducidad a 55 s (`PERMISSION_WAIT_MS`, sin decidir nunca por defecto); `PreToolUse`/`PostToolUse`/`Stop` de la misma llamada (clave sesión+herramienta+entrada, sin `tool_use_id`) limpian el pendiente; `tag_pending`/`invalidate_pending` (un `seq` solo vale en el helper que lo asignó: tras reconexión caduca).
- `panel_driver.rs`: `decide(gen, seq, decisión, motivo)` -> `0x09 HookDecision` por el pool; `mark_expired` si el envío falla.
- `sessions.rs`: `pane_of_pid` / `locate_pane` (D5, QA 29): la sesión de `claude` se casa con su panel tmux subiendo por `ppid` desde el pid del listado de agentes (un `wsl.exe --exec`, con tope), no por nombre/cwd.
- `panel_view.rs`: bandeja con tokens (herramienta, resumen truncado en texto plano, «Pedido a las HH:MM», **Denegar / Permitir / Ir al terminal ›**); caducada -> «Responde en el terminal». `tabs.rs`: `decide_pending` (hilo de fondo, sin bloquear la UI).
- Verificación: `decide:allow|deny` (reintenta cada 300 ms hasta 90 s), `bench/run30.sh perm` (cliente `agm-helper hook` REAL contra el helper aislado con fixtures de `crates/agm-core/tests/fixtures/hooks/`), `bench/dev30.ps1`, `bench/gate30.ps1`.

## Criterios de aceptación
| Criterio | Resultado |
|---|---|
| A2 = Sí: allow -> la herramienta se ejecuta sin prompt; deny -> se rechaza | **Hecho a nivel hook, pendiente con `claude` real.** App Windows + helper aislado + cliente `hook` real: Permitir -> stdout `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}` en 1,2 s; Denegar -> `behavior":"deny","message":"Denegado desde AGCIA"` en 1,6 s (`hook-allow.txt`, `hook-deny.txt`; mismo formato que `fixtures/hooks/out.allow.json`/`out.deny.json`, aceptado por `claude` 2.1.329 en el spike 18). Tras aplicar, el log muestra «0 esperando permiso»/tarjeta fuera de Permiso (el estado limpia `pending`). La prueba con `claude` real (allow/deny/expiración) **no se hizo**: exige config de `claude` propia o tocar `~/.claude`; queda como prueba manual del usuario. |
| Responde en el terminal -> la bandeja retira la petición; salida tardía sin efecto; 55 s -> el hook sale sin decisión y «responder en el terminal» | **Hecho.** Tests: `respondiendo_en_el_terminal_la_bandeja_retira_la_peticion_y_la_salida_tardia_no_tiene_efecto`, `sin_accion_del_usuario_nunca_se_decide_y_caducada_tampoco`, `la_peticion_caduca_a_los_55_s_sin_decidir_por_defecto`, `el_seq_de_un_helper_nuevo_...` (panel.rs, panel_driver.rs; limpian Stop y PostToolUse). Real: sin acción, el hook salió sin salida a los 55 s (`hook-expira-55s.txt`; ver nota de reloj) y la tarjeta pasó a «Responde en el terminal» (`bandeja-expirada.png`). |
| B2: «ir al terminal» enfoca el panel correcto en < 300 ms | A2 = Sí, así que B2 no es el plan; el botón existe igualmente (`Command::Focus`) y ahora casa por pid (D5). Test `sesion_de_claude_casada_con_su_panel_por_pid` y `wsl_hostile::casar_sesion_con_panel_por_pid_no_ejecuta_nada_con_sockets_hostiles`. **Latencia de la consulta `wsl.exe` + enfoque sin medir** (sin sesión `claude` real en un panel; Windows sin interop al final, ver Pendientes). |
| Petición con comandos hostiles se muestra sin ejecutarse | **Hecho.** `wsl_hostile.rs` (petición hostil por helper real, el texto no llega a ningún shell; pid/socket hostiles en la consulta). La bandeja pinta el resumen como texto plano truncado (`bandeja-vigente.png`: comando con `&&` mostrado, no ejecutado). |
| D5 (QA 29): casar sesión con panel por pid | **Hecho** (`sessions.rs::pane_of_pid`, `tree.rs`, tests anteriores). |

Capturas: `bandeja-vigente.png` (Denegar/Permitir/Ir al terminal), `bandeja-expirada.png` («Responde en el terminal»). Nota: en las capturas aparece una segunda tarjeta «agcia» vacía y dos sesiones externas reales del usuario (listado `claude agents`, sin botones porque no tienen petición correlacionable); es artefacto del guion de prueba, no de la bandeja.

Nota de reloj: el reloj de pared de WSL2 corre ~6 % más rápido que el monótono (20 s medidos 21,4 s con `timeout 20 tail -f /dev/null`); por eso el hook de 55 s se midió en 58,9 s de pared. No es un defecto del helper (`AGM_HOOK_WAIT_MS=5000` -> 5,1 s).

## check
`scripts/check.sh` completo: OK (build Windows, build/tests WSL helper+proto+tree+agm-core con `--include-ignored`, agm-theme contraste y literales NFR-9 bloqueante, 0 dependencias, 0 gpui en agm-core, `cargo deny`). Hubo que arreglar tras el merge con la 31: dos inicializadores de tests de `notify.rs` (`pid`, `gen`, `expired`). Clippy: sin avisos nuevos en lo tocado (`#[allow(too_many_arguments)]` en las dos funciones de render con el nuevo `decide`, alias `DecideFn`); los demás avisos son previos.

## Rendimiento (base = qa38 8a9f45b, new = rama; release, test-hooks, alternados, `bench/gate30.ps1`)
Ventana **sin primer plano** (escritorio ocupado; `otra-ventana-delante`): GPUI limita a ~30 fps, las cifras absolutas de NFR-2 no valen, solo la diferencia base/new. Carga del host 15-43 %.

| NFR | base | new | Δ |
|---|---|---|---|
| NFR-2 `--bench latency` n=200 ×3, app p50 | 35,25 / 35,14 / 35,13 (media 35,17) | 35,23 / 35,06 / 35,48 (media 35,25) | +0,08 ms (sin regresión; absoluta **pendiente con ventana activa**) |
| NFR-2 app p95 | 40,34 / 39,03 / 39,80 (39,72) | 39,88 / 39,86 / 40,24 (39,99) | +0,27 ms |
| NFR-1 templado, `window` p50 (3 rondas × 10) | 174,1 / 175,0 / 165,4 (171,5) | 189,1 / 167,8 / 165,5 (174,2) | +2,7 ms (ronda 1 de `new` con ruido; rondas 2-3 iguales) |
| NFR-1 `ready` p50 | 207,2 | 209,2 | +2,0 ms (límite 300) |
| NFR-1 primer fotograma interno p50 | 186,6 | 188,1 | +1,5 ms (≤ 5) |
| NFR-1 «frío» (sin vaciar caché) window | 184,2 | 171,9 | −12,3 ms |
| NFR-6 idle 5 min | **no medido** | **no medido** | ver Pendientes |

JSON en `bench/results/agm-none-{latency,startup}-dev30-*.json`.

## Pendientes (usuario / siguiente ronda)
1. **Prueba manual con `claude` real** (allow, deny, expiración 55 s, responder en el TUI mientras la bandeja está abierta, modos `acceptEdits`/`auto` sin `PermissionRequest`): no hecha, para no tocar `~/.claude/settings.json`.
2. **Clic físico** en Permitir/Denegar y en «Ir al terminal»: el escritorio estaba ocupado; el clic se verificó por el paso `decide:` (mismo `decide_pending`).
3. **NFR-6** (idle 5 min ×3, base/new): `gate30.ps1 -What idle` no pudo ejecutarse; el interop WSL->Windows dejó de responder (`UtilAcceptVsock ... accept4 failed 110`) tras terminar NFR-1/2. Comando: `.\gate30.ps1 -What idle -Base ...\base\agcia.exe -New ...\new\agcia.exe -Rounds 3 -Minutes 5`. NFR-2 absoluta (p50 < 10 ms) y NFR-6 con 6 `claude` reales también requieren escritorio libre.
4. Latencia de «Ir al terminal» (< 300 ms) con una sesión `claude` real en un panel.
5. Muestras reales aún sin capturar (story 26): `Notification` idle/input, `StopFailure`, `PermissionRequest` de Edit/WebFetch con otros `permission_mode`.
