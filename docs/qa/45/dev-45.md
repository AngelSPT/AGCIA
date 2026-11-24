# Story 45 — evidencias del Dev (sesiones externas operables y sin «Permiso» obsoleto; FR-34, S51, S67, S77)

Entorno: Windows 11, copia propia `C:\Users\angel\dev\dev45` (BORRADA al final con `target\`, `bin\`, `run*`), rama `worktree-agent-a0b1c9b1b0a4c9147` sobre d9bff65, builds `--release --features test-hooks` base (d9bff65) y new alternados. Estado/socket aislados (`dev45t`, helper en `/tmp/dev45/agm-helper` con `XDG_RUNTIME_DIR` propio `/tmp/agm-iso-*`): nunca se tocó `~/.claude/settings.json` ni el `hook.sock` real. QA 44 corría en paralelo con sus carpetas (`qa44*`) y su tmux `dev44i`: no se tocaron; mis puertas NFR esperaron a que terminase su idle.

## Causa del caso real
`/home/angel/PROYECTOS/alicia-agent` es una sesión `kind: background`, `state: blocked`, sin pid (`claude agents --json`). Nada la resolvía: el estado «Permiso» solo salía por un hook o por el listado en reposo, y la fila externa no tenía clic ni bandeja. Con este cambio, en la propia app aislada esa fila REAL pasa a «? Desconocido · sin confirmar» y se puede descartar (ver capturas a1, a4, b4, c1).

## Cambios
- `agm-core/src/panel.rs`
  - `PERMISSION_STALE_MS = 120_000` y `STALE_DETAIL = "sin confirmar"`. `SessionBook::tick`: una sesión en `WaitingPermission` sin ningún hook nuevo durante 120 s pasa a `Unknown` (limpia `pending`, `detail = «sin confirmar»`, marca interna `stale`).
  - Sin repromoción: con `stale` el listado (`apply_agents`, rama de sesiones solo-listado) no vuelve a promover a `WaitingPermission`; un hook nuevo limpia `stale`. Si el listado dice reposo, la sesión degradada pasa a `Done`. `Unknown` ya no es sondeada (no es «activa»), así que no genera plazos.
  - `next_wake`: añade el plazo `last_event_ms + 120 s` como disparo ÚNICO y SOLO con el Panel visible (con el Panel oculto se aplica con `tick` al siguiente mensaje o al mostrarlo; mismo criterio que la caducidad de 55 s). Una vez aplicado, el plazo desaparece.
  - `dismiss(session_id)`: guarda el contador de hooks aceptados (`events`, monótono; equivalente a «`last_event_ms`» pero inmune a empates de reloj) y oculta la fila de `views()` (y por tanto de recuentos y snapshot) hasta un hook posterior. Acción local: no toca la sesión de `claude`; el listado y el paso del tiempo no la devuelven.
- `agm-core/src/panel_driver.rs`: `PanelDriver::dismiss` + `Msg::Dismiss`. Sin sondeo nuevo.
- `agm-ui/src/panel_view.rs`: fila externa (`external_row`): clic = «Abrir»; bandeja reutilizada (`tray` generalizada: clave de ids y acción secundaria; «Abrir carpeta ›» en vez de «Ir al terminal ›») con allow/deny por `session_id`+`seq` (`decide_pending` no usa proyecto); botón «Descartar»; texto «· sin confirmar» (`external_hint`) junto al estado degradado.
- `agm-ui/src/tabs.rs`: `open_external(cwd)` = `open_or_focus(to_windows(cwd, distro))` (al existir la pestaña, `project_of(cwd)` reasigna la sesión a su tarjeta; cwd inexistente ⇒ aviso de `cfg.check`), `dismiss_external`, y pasos test-hooks `openext:<n|texto>` / `dismissext:<n|texto>`.
- Sin campos en `state.json`, sin temporizadores, solo tokens existentes (`no_literals` y contraste NFR-8 OK).

## Decisión a revisar (QA)
La caducidad de 120 s se aplica a TODA sesión en «Permiso» sin hooks nuevos, no solo a las externas (S77 y la arquitectura §9.6 no la limitan a las externas). Consecuencia: una tarjeta de proyecto con un diálogo de permiso REAL abierto más de 2 min sin ningún hook nuevo pasa a «Desconocido · sin confirmar» (el diálogo de `claude` sigue vivo; el hook ya había salido a los 55 s). Es lo que pide el AC («con “Permiso” de horas sin hook vivo se degrada»); si se prefiere limitarlo a filas externas es un cambio de una línea en `tick`.

## Pruebas automáticas
| Comprobación | Resultado |
|---|---|
| WSL `cargo test -p agm-core --lib -- --include-ignored --test-threads=1` (tras `cargo build -p agm-helper`) | **266 OK** (6 nuevos `s45_*` de modelo) |
| WSL `cargo test -p agm-core --test panel_driver -- --include-ignored` (helper real aislado) | **9 OK** (2 nuevos: decidir una externa por `session_id`+`seq`, y degradación a 120 s + descartar + reposo sin vueltas ni consultas) |
| Windows `cargo.exe test -p agm-ui -p agm-theme` | `agm-ui` **44 OK** (1 nuevo), `agm-theme` 10 + 8 + 1 OK (contraste NFR-8, `no_literals` NFR-9) |
| `cargo deny check` / `cargo tree -p agm-core \| grep -c gpui` | advisories, bans, licenses, sources OK / 0 |
| clippy `-p agm-core` (WSL) y `-p agm-ui` (Windows) | sin avisos nuevos en `panel.rs`, `panel_driver.rs`, `panel_view.rs` ni en las líneas nuevas de `tabs.rs` (los de `tabs.rs` 44-83, `tree.rs`, `term*.rs` son previos) |

Tests de modelo (reloj simulado, `panel::tests::s45_*`): caducidad a 120 s exactos y no antes; el listado `waiting` durante 2 min más NO repromueve (4 rondas); listado `idle` ⇒ `Done`; un hook nuevo repromueve y vuelve a caducar; sesión solo-listado «waiting» de horas ⇒ `Unknown` sin repromoción; un `Stop` antes del plazo no se degrada; `next_wake` = disparo único (tras aplicarlo, `None`) y Panel oculto ⇒ `next_wake None`, 0 consultas; `dismiss` oculta fila y recuentos, no reaparece con listado ni tiempo, reaparece con un hook nuevo, es re-descartable; la externa conserva `pending` decidible con su `seq`/`gen` y al abrir su carpeta `project_of` la reasigna a su tarjeta.

## E2E (app Windows real `--features test-hooks`, helper aislado; capturas `docs/qa/45/`)
`bench/dev45.ps1` (copia de `dev30.ps1` con rutas propias) + `bench/run45.sh` (hook `agm-helper hook` REAL contra el helper aislado). Los pasos `decide:allow` y `openext/dismissext` del guion equivalen al clic (mismo `decide_pending`/`open_external`/`dismiss_external`); no se hizo clic físico.

| Caso | Resultado |
|---|---|
| A. `PermissionRequest` sintético desde `/tmp/dev45/alicia-agent` (externa) | `a1-bandeja-externa.png`: fila «◆ Permiso · /tmp/dev45/alicia-agent», bandeja con comando, **Denegar / Permitir / Abrir carpeta ›** y «Descartar». Permitir (`decide:allow`): el hook devuelve `{"hookSpecificOutput":…"behavior":"allow"}` (`hook-a-allow-externa.txt`; log «bandeja: Allow sesión sess-45-ext seq 1»), la fila pasa a «Trabajando» (`a2`) |
| A. Abrir | clic en la fila REAL `gestor-multiproyecto` (índice 0): log «abrir sesión externa … -> \\wsl.localhost\Ubuntu\home\angel\PROYECTOS\gestor-multiproyecto», «pestaña abierta», y al volver al Panel la sesión está en SU tarjeta, ya no en «fuera de los proyectos» (`a3`, `a4`) |
| B. Caducidad real | `PermissionRequest` externo sin respuesta: +55 s el hook sale sin decisión (59,6 s de pared; `hook-b-expira.txt`) y la bandeja pasa a «Responde en el terminal» (`b2`); a **+120,0 s exactos** (log: rev 3 a 499 724 ms, rev 5 a 619 724 ms) «1 esperando permiso» pasa a 0 sin ningún hook ni consulta (`log-b.txt`). El listado real seguía diciendo `blocked` en las consultas de 30 s y no la repromovió |
| B. Descartar | `dismissext` ⇒ la fila desaparece (`b4-descartada.png`) y las consultas de 30 s posteriores no la devuelven |
| C. Fila REAL `alicia-agent` (`kind: background`, `blocked`, la del usuario) | `a1`/`a4`/`b4`: «? Desconocido · sin confirmar» con «Descartar» y clic para abrir; `c1` + `log-c-oculto.txt`: descartada, no reaparece tras la consulta de 30 s con el Panel visible |
| D. `claude` REAL (haiku, `-p`, `--setting-sources project --settings` aislado, `XDG_RUNTIME_DIR` aislado; NO se cargaron las settings del usuario) en cwd externo `/tmp/dev45/alicia-agent` | `echo` no pide permiso (auto-permitido). `touch … && ls` SÍ: toast «Claude pide permiso», `bandeja: Allow` sobre su `session_id` real, `claude` terminó con `OK` y creó el fichero (`claude-real-out.txt`, `log-d-claude-real.txt`, `d1`) |
| E. cwd inexistente | `e1-cwd-inexistente.png`: aviso «la carpeta no existe: \\wsl.localhost\Ubuntu\tmp\dev45\noexiste» y sin pestaña nueva |

## S51 / NFR-6: sin sondeo extra
- Con el Panel OCULTO y una sesión REAL «Trabajando» (la del propio `claude` que ejecuta esta sesión): `driver_wakeups` constante en 12 durante 70 s (`log-c-oculto.txt`): 0 vueltas, 0 consultas.
- Con el Panel visible las vueltas siguen siendo las de S51/S52 (consulta de 30 s con sesión activa); el plazo de 120 s es una vuelta puntual (test de driver: tras degradarse, vueltas y consultas constantes en 3 s).

## Puertas NFR (`bench/gate45.ps1`, base d9bff65 vs new, alternadas; JSON en `bench/results/*dev45*`; host con carga 2-22 %, otra ventana delante; QA 44 había terminado su idle)
| NFR | base | new | Δ | Límite |
|---|---|---|---|---|
| NFR-2 `--bench latency` n=200 ×3, app p50 (ms) | 1,057 / 1,166 / 1,192 (media 1,138) | 1,698 / 1,543 / 1,394 (media 1,545) | **+0,41** | < 10 absoluto; +1 relativo: PASA (holgura 0,59) |
| NFR-2 app p95 (ms) | 5,78 / 4,76 / 4,94 (5,16) | 6,55 / 5,80 / 5,95 (6,10) | +0,94 | informativo |
| NFR-1 externo templado, mediana de 10 por ronda ×3 (ms) | 319,3 / 318,9 / 524,8* | 318,8 / 307,2 / 331,6 | mediana de rondas 319,3 → 318,8 (−0,5) | +5 relativo PASA; absoluto > 300 en ambos (host cargado; mismo hallazgo que 40-42) |
| NFR-6 idle 5 min ×3, `--cmd bash --no-tmux`, media % de un núcleo | 0,0727 / 0,0571 / 0,0623 (0,0640) | 0,0416 / 0,0833 / 0,0573 (0,0607) | **−0,003 pt** | < 1 %; +0,1 pt: PASA |
\* base r3 con un valor atípico de arranque (carga del host); no afecta a la mediana de rondas.
La Δ de latencia (+0,41 ms) está dentro del ruido de orden/ventana (new siempre corre segundo, otra ventana delante) y el cambio no toca la ruta de entrada→pantalla; QA puede repetirla con el orden invertido si quiere cerrar la duda.

## No verificado
- Clic FÍSICO en Permitir/Denegar/«Abrir carpeta ›»/«Descartar» (los pasos del guion usan las mismas funciones; el escritorio estaba en uso).
- NFR-6 con 6 `claude` reales (se usó `--cmd bash --no-tmux` idéntico en base y new, como en 40-43) y NFR-1/NFR-2 absolutos con host quieto.
- Permiso real de `claude` interactivo en tmux (se usó `claude -p`, mismo hook `PermissionRequest`); la bandeja vigente de una sesión real no se capturó (la decisión escrita en el guion llega en < 1 s); sí la sintética (`a1`).
- Captura de la fila degradada de la sesión SINTÉTICA a +120 s (se verificó por log y por modelo; la visual de «? Desconocido · sin confirmar» está en `a1`/`b4` con la sesión real).

## Limpieza (CLAUDE.md)
Capturas, logs, JSON y salidas traídos a `docs/qa/45/` y `bench/results/` antes de borrar. Borrados al terminar: `C:\Users\angel\dev\dev45` completo (con `target\`, `target\bin\`, `target\run*`), sockets tmux `dev45t`, procesos de la app, `/tmp/dev45`, y el `target/` del worktree WSL. No quedan Monitors ni procesos en segundo plano.
