# Resultados de cierre de v1 (story 37)

Máquina de destino (S1), 2026-11-23, build **release sin ganchos de test** de la rama `worktree-agent-a8d0e2d25601851bd` (master 3477cf0 + el arreglo de RAM de abajo), copia de compilación Windows borrada al final. Estado, sockets tmux (`v1m`, `dev24i`) y `LOCALAPPDATA` de prueba; `claude` real. Host: escritorio desbloqueado, usuario sin tocar el equipo ≥ 11 min (GetLastInputInfo), VS Code en primer plano (la ventana de `agcia` NO estaba delante: GPUI la limita a 30 fps, no afecta a CPU en reposo ni a RAM), carga de CPU del host 7–34 %. Harness: `bench/cierre37.ps1` (envuelve `mvp.ps1`, `startup.ps1`, `ram.ps1`, `idle24.ps1`); capturas `bench/cap37.ps1`. Cada cifra sale del JSON de `bench/results/` indicado (campo entre paréntesis).

## 1. NFR frente a la línea base del MVP (NFR-10)
Línea base MVP = `*-dev15-mvp10.json` (story 15). «Misma sesión» = binario del MVP (commit c43c07e, story 16) compilado y medido hoy con el mismo estado y las mismas 10 sesiones (la deriva del host entre el 20 y el 23 es real: el MVP da +7,7 MB hoy).

| NFR | Objetivo | MVP (línea base) | v1 (final) | Estado | JSON v1 |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles, n=10 templados | < 300 ms p50 | p50 200,3 / p95 258,6 (`agm-none-startup-dev15-mvp10`); misma sesión 154,7 / 206,1 (`agm-none-startup-mvpbin-mvp10`) | ventana p50 **178,4** / p95 216,9; frío 5 s 167,0; 1.er frame desde CreateProcess 233,4 | **Pasa** | `agm-none-startup-v1fix-mvp10` (`p50`, `p95`, `cold.window_ms`, `int_first_frame_from_cp_ms_p50`) |
| NFR-6 CPU reposo, 6 `claude`, 5 min, n=3 | < 1 % de núcleo | 0 / 0,016 / 0,021 % (`agm-none-idle-dev15-claude6-run{1,2,3}`) | **0,073 / 0,120 / 0,073 %** (36 procesos; `wakeups=0` en el log de las 3 tandas) | **Pasa** | `agm-none-idle-v1fix-claude6-run{1,2,3}` (`mean_pct_core`) |
| NFR-4 RAM 10 paneles (Private WS, 60 s) | < 150 MB y NFR-10: no subir > 10 MB | 111,8 MB (`agm-none-ram-10-dev15-mvp10`); misma sesión 119,5 (`agm-none-ram-10-v1-mvpbin-mvp10`) | **125,6 MB** (56 procesos): **+6,1 MB** frente a la misma sesión, +13,8 frente al JSON del 20 (deriva del host: wsl.exe del propio MVP +4,6 MB) | **Pasa** (con la salvedad de la deriva) | `agm-none-ram-10-v1fix-mvp10` (`private_ws_mb_p50`, `process_count`) |
| NFR-7 restauración 10 paneles | < 2 s | p50 1466, recuperación 1324 (`agm-none-restore-dev16`) | p50 **1290** / p95 1377; tras `kill-server` 1399 ms, 10/10 con `claude` en marcha, mismos PID 5/5 | **Pasa** | `agm-none-restore-v1` (`p50`, `p95`, `recovery_ms`, `recovery_panes_with_claude`) |
| NFR-2 latencia app (informativo, FR-19) | < 10 ms | app p50 9,6 (`agm-none-latency-dev15`) | app p50 **1,21 / 1,19 / 1,19 ms** (n=200) | Pasa | `agm-none-latency-v1fix-new-r{1,2,3}` (`app_p50`) |
| NFR-8 contraste | ≥ 4,5:1 texto / 3:1 componentes | — | `agm-theme` `contrast` 10/10 | **Pasa** | `docs/qa/37/check-resumen.txt` |
| NFR-9 tokens | 0 literales | — | `no_literals` 8/8 (+ `titlebar` 1/1); `check.sh` OK | **Pasa** | `docs/qa/37/check-resumen.txt` |

**Fallo hallado y corregido (NFR-10, NFR-4).** El primer binario de v1 midió **145,2 MB** (`agm-none-ram-10-v1-mvp10`, +25,8 MB sobre el MVP de la misma sesión: **Falla** NFR-10; absoluto < 150 por poco). Bisección con 1 panel (`agm-none-ram-1-v1-1pane-small-*`, Private WS total / agcia.exe): MVP 41,0 / 33,6; story 36 47,1 / 39,8; story 31 56,1 / 41,0; **story 38 76,6 / 61,5**; master 77,2 / 62,1; master con `AGM_TITLEBAR=native` 55,4 / 40,4. Causa: el botón cerrar de la barra de título propia (story 38) se pintaba con `paint_path`; el primer trazo hace que el renderizador toque sus texturas MSAA de rutas (tamaño de ventana) y el proceso gana ~21 MB. Arreglo de 1 función (`crates/agm-ui/src/window_frame.rs`): la «×» es texto de la fuente de la interfaz (sin trazos). Resultado 1 panel: 56,3 / 55,8 (`...small-fix{1,2}`); 10 paneles 125,6 MB. **La × queda más pequeña/fina: revisión estética de QA y usuario** (`docs/qa/37/01-pestanas-paneles.png`, `14-ventana-maximizada.png`). Con las ventanas más grandes (4K, maximizada) la penalización del trazo habría sido mayor.

## 2. Escenario PRD v1 (§5), punto por punto
| # | Criterio | Evidencia |
|---|---|---|
| 1 | Spike A2 con veredicto antes de FR-13 | `docs/spike-a2.md`, `docs/qa/18.md`: **A2 = sí** (decisión por stdout del hook; A8 cerrada). |
| 2a | Permiso → panel «esperando» < 1 s | `docs/qa/29.md` (claude real, n=4): −573, −12, −87, −528 ms (negativo = el panel se adelanta); captura `docs/qa/37/07-panel-global-bandeja.png` (Permiso + Denegar/Permitir/Ir al terminal). |
| 2b | Notificación con clic que lleva al terminal | `docs/qa/31.md`: toast real < 1 s (fondo y minimizada), dedup. **Clic en el toast sin verificar** (D1 media, condición de la 31; si falla → A12 `agcia://`): checklist §4. |
| 2c | Allow/deny desde el panel se aplica en la sesión | `docs/qa/30.md` con hook real: allow 1,85 s, deny 1,98 s, expira a ~55 s → «Responde en el terminal». |
| 2d | Campo desconocido no hace fallar la app | tests `evento_con_campos_desconocidos_llega_con_raw_integro` (`crates/agm-helper/tests/hooks.rs`) y `campos_desconocidos_se_toleran` (`state.rs`); `check.sh` OK. |
| 3 | Fase/feature de `agf` visibles | `docs/qa/32.md` (insignia ~150 ms, rama y M/A/?); captura `01-pestanas-paneles.png` (barra: «implementacion · v1 cierre 1/2»). |
| 4 | Editar y guardar conserva codificación y EOL | `docs/qa/34.md` (CRLF Windows-1252, solo cambian los bytes insertados; conflicto C/R/S), `docs/qa/33.md`; capturas `03-editor.png`, `04-editor-cierre-sucio.png`. |
| 5 | Deuda UX (FR-25) | `docs/qa/19.md`: arrastres fuera 8/8 + 4/4 sin modo copia, cierre sin sesiones huérfanas; `docs/qa/20.md`: teclas muertas/AltGr en paleta y visor sin fuga a tmux; confirmación de cierre (S42): `12-dialogo-cerrar-con-proceso.png`. |
| 6 | Visual: NFR-8/9/10 «Pasa» y capturas revisadas | NFR-8/9/10 arriba; 15 capturas en `docs/qa/37/`: pestañas+paneles (01), árbol+visor (02), editor (03/04), paleta (05/06), panel global con bandeja (07/15), vacíos (08–11), diálogo (12), panel terminado (13), maximizada (14). Revisión de QA y **aprobación del usuario pendientes**. |
| 7 | FR-19 | NFR-2 arriba; CPU árbol en ráfaga ~1 % de núcleo (`docs/qa/35.md`); Nerd Font sin cajas (`docs/qa/22.md`, `01-pestanas-paneles.png`). |

**Sin migración de estado.** `state.json` sigue en `version 3` (`SCHEMA_VERSION`; `migrate` solo sube v1/v2 y tolera campos desconocidos): el estado del MVP abrió en v1 y el de v1 volvió a abrir en el binario del MVP (10/10 paneles en ambos, `agm-none-ram-10-v1-mvpbin-mvp10`: 56 procesos). Los hooks son opt-in (`install-hooks`); sin AGCIA abierta salen en 1–2 ms y `claude` sigue con su diálogo (S49). **FR-14 y FR-18 fuera (v2):** no hay `statusLine` propia ni PTY nativa en el helper (`main.rs`: «Sin PTYs (v2)»).

## 3. Lo que no se pudo medir / límites
Arranque en **frío real** (tras reinicio; `bench/cold.ps1`) y NFR-2 con la ventana delante; teclado/ratón físicos (el escritorio estaba libre pero no se inyectó entrada: las capturas son `PrintWindow`); clic en toasts; `wsl --shutdown` real (prohibido a los agentes). La recuperación se probó con `tmux kill-server` del socket propio.

## 4. Checklist manual para el usuario
1. Reinstalar el helper (`scripts/install-helper.sh`) y `agm-helper install-hooks` sobre el `settings.json` real, comprobando que queda `.bak` y 9 eventos `# agm-managed`; `uninstall-hooks` revierte (S49 ya lo hizo una vez: repetir con el binario final).
2. `wsl --shutdown` real: cada pestaña se relanza con `claude --continue` (aviso ~2 s); `bench/cold.ps1` tras reiniciar Windows y Win+L con el parche (36).
3. Teclado/ratón reales: Ctrl+Shift+P/paleta, teclas muertas y AltGr (040A/080A) en paleta, visor y editor; selección por teclado y ratón en el Panel (29).
4. `claude` real con la bandeja: permitir/denegar, expira a ~55 s, responder en el terminal, `acceptEdits`/auto sin bandeja; clic físico y «Ir al terminal» < 300 ms (30). Clic en el toast con la app al fondo, minimizada y desde el centro de notificaciones; sin toast con la pestaña enfocada; si falla, implementar A12 (31).
5. Barra de título (38): arrastre y doble clic, Snap/Win+Flechas, Alt+Espacio físico, cursores de borde, barra de tareas oculta, DPI 125–200 % y mixto, borde 1 px/Narrador, NFR-2 absoluto con la ventana delante y NFR-6 con 6 `claude`. **Nuevo (37):** la «×» ahora es texto: aprobar su aspecto.
6. Aprobar las capturas de `docs/qa/37/` con el criterio «limpio, elegante, software/IA/desarrollo»; revisar `docs/qa/capturas-29/fix-d3-d4-panel.png` (rutas reales) antes de publicar (29).
7. Limpieza opcional: restos antiguos `/tmp/agm-iso-*` de ejecuciones previas de `cargo test` (los de esta story ya están borrados; `~/.claude.json` no recibió entradas de las carpetas de prueba).
