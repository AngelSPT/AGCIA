# Story 82 — notas de Dev para QA

Rama `worktree-agent-a694f5ebf4fe12cda`. Alcance: gesto Ctrl+clic de enlaces en la terminal (FR-66, FR-68, FR-69 OSC 8/URL partida, FR-65 AC6 en UI).

## Qué se hizo
- `agm-ui/src/term_links.rs` (nuevo, PURO, con tests): `logical_line` (unión por `WRAPLINE` o última columna no blanca + primera de la siguiente; tope 4 filas; variante unida primero y solo-la-fila después; celdas `WIDE_CHAR_SPACER` omitidas, ancho 2), `spans_of`, `osc8_span`, `LinkEv` y `link_gate` (tabla de transiciones down/up/move). Tests: WRAP, última columna, cajas de TUI, tope 4, anchos, dos rutas contiguas, OSC 8, la tabla completa de `link_gate` y una simulación `sep_gate + link_gate` con conteo de informes a la PTY.
- `agm-ui/src/term_view.rs`: `TermEvent::OpenLink(Target)`, `LinkCfg` (en `TermConfig::link`), `TmuxOps::cwd`, estado de enlaces (`link_hover`, `link_down: Option<Option<Cand>>`, `last_pos`, `link_mod`, `hover_cell`, `pending_open`, `link_paint`), `LinkResolver` por panel creado en `start()` (su `ready` envía `Msg::LinkReady`; el frame nunca espera), hover perezoso (solo `on_mouse_move` con Ctrl sin botón, `on_modifiers_changed`, down), subrayado hairline `accent.base` en `paint` (sin token nuevo), `.cursor_pointer()` mientras hay hover, descarte del subrayado si el bucle de filas sucias toca una fila subrayada, invalidación del cwd con Intro en `on_key`.
- `agm-ui/src/tabs.rs`: `new_term` (crea el `TermView` y suscribe `TermEvent::OpenLink` -> `open_target`; sustituye a los 5 `TermView::new` directos). Solo `test-hooks`: `AGM_TEST_URL_LOG=1` registra la llamada de `open_url` y NO abre el navegador.
- `agm-core/src/termlink.rs`: `link_variants(&Cand, distro, with_root) -> Vec<linkcheck::Variant>` (mapeo `Abs|Home|Cwd|Root`; `with_root` falso si la pestaña no tiene raíz). `agm-core/src/linkcheck.rs`: `LinkResolver::path_of(&Variant)` (ruta concreta que `lookup` comprobó, con el cwd cacheado).
- `agm-app/src/main.rs`: cablea `TmuxOps::cwd` desde `ScrollRoute::cwd_for_session` y `LinkCfg` (`HelperBackend::new(pool, distro, cwd)`; raíz POSIX de la pestaña, `Root` de la pestaña, distro).
- `tmux/agm.conf`: `if-shell` de versión >= 3.4 -> `set -as terminal-features ",*:hyperlinks"`. **Síncrono (sin `-b`)**: con `-b` el `if-shell` corría después de unirse el primer cliente y el cliente nacía sin `hyperlinks` (verificado con `list-clients -F '#{client_termfeatures}'`). No toca `~/.tmux.conf` ni servidores en marcha.
- `agm-core/src/shortcuts.rs` (`terminal.open_link`, «Ctrl+clic», ámbito Terminal) y su fila en `docs/manual-usuario.md` (el test de sincronía lo exige; la story 83 puede reescribir el texto).
- `bench/dev82-in.ps1`: harness de entrada real (derivado de `dev78-in.ps1`, con captura que aborta si la app no está en primer plano).

## Reglas de QA 80/81 cumplidas
- Nada se subraya ni se abre sin veredicto `Known` del `LinkResolver` (salvo URL `http(s)` y OSC 8 `http(s)`). `«example.com»`, `and/or`, `src/nope.rs` no se subrayan (probado en real).
- `Target::Dir`: `target_for` recibe el `Root` de la pestaña, así que `reveal_dir` lo trata como interno; verificado en real: Ctrl+clic en `/tmp/.../docs` selecciona la carpeta en el árbol y el visor NO cambia (sin `OpenFile`).
- Ctrl+clic fuera de un menú contextual abierto lo cierra (también `close_menu` en `on_link_down`) y no abre nada: verificado en real.

## Decisiones / desviaciones a revisar
1. `link_mod` = Ctrl sin Mayús/Alt/Windows. Ctrl+Mayús+clic sobre un enlace se comporta como hoy (verificado: no abre y no manda informe).
2. Tras un Ctrl+clic que abre algo, el foco pasa al visor y el terminal deja de recibir `on_modifiers_changed` (R55): se llama a `clear_hover` al emitir `OpenLink` y en `sync_focus` al perder el foco (si no, quedaba un subrayado obsoleto; detectado en real y corregido).
3. Límite de la plataforma: GPUI/Windows solo repone el cursor del sistema en el siguiente movimiento (`WM_SETCURSOR`; el vendor no llama a `SetCursor` si ya hay cursor). Al soltar Ctrl el SUBRAYADO se retira al instante sin mover el ratón, pero el icono de mano se queda hasta el próximo movimiento (se midió con `GetCursorInfo`). Idem cuando la rejilla cambia bajo el subrayado. No se parcheó el vendor.
4. `Kind::Other` (FIFO, dispositivo) no es enlace.
5. Un candidato OSC 8 con esquema no soportado (`javascript:`) no se enlaza, pero la gramática sigue mirando el texto visible (si fuese una URL `http(s)` o una ruta existente se enlazaría como texto normal).
6. `Hover.target` no se guarda (el clic siempre recalcula); `same_link` compara `(kind, raw, line, col)` y no los índices (la variante unida y la simple dan índices distintos).
7. El cwd (`pane_current_path`) se invalida con Intro del TECLADO de la app; `send-keys` por tmux no pasa por `on_key` (en las pruebas se esperó el TTL de 5 s).

## Pruebas
- WSL: `cargo test -q -p agm-core --lib` 514 ok / 7 ignorados; `-p agm-ui --lib` 102 ok; `-p agm-theme` 13 ok (contraste NFR-8 y literales NFR-9); `cargo deny check` ok. clippy: sin avisos nuevos en lo tocado (los de `term_view.rs` 261/2120/2206 y `tabs.rs` son anteriores).
- Windows real (una copia `C:\Users\angel\dev\agm-d82`, release `--features test-hooks`, helper propio por `AGM_HELPER_BIN`, estado y socket `-L agm-d82-t`, `mouse on`, proyecto WSL `/tmp/agm-d82/proj`):
  - Captura de bytes de la PTY con un programa propio (`mouselog.py`, ratón SGR 1000/1002/1003/1006 pedido por la app): Ctrl+clic fuera de enlace, Ctrl+arrastre y Ctrl+hover => 0 informes de down/up/arrastre/movimiento con Ctrl (solo llegan los movimientos SIN Ctrl previos a pulsar Ctrl, `<35;…M`). Clic simple => `<0;x;yM` + `<0;x;ym`; arrastre => informes de arrastre; rueda => `<64;…`; clic con down SIN Ctrl y Ctrl pulsado antes del up => `down`, `move`, `<16;…m` (par completo). Shift+clic y Ctrl+Mayús+clic sobre enlace => sin informe y sin abrir (selección local como hoy). Clic derecho => menú propio.
  - Subrayado `accent.base` hairline y cursor mano (`GetCursorInfo` = HAND) con Ctrl sobre ruta, URL, OSC 8 `http` y `file`; ARROW sobre `src/nope.rs`, `«example.com»`, `and/or`, `javascript:` OSC 8 y `file:///etc/passwd` como texto.
  - Ctrl+clic: archivo (`Read(src/a.rs)` -> línea 1), `src/a.rs:12:5.` (cursor en 12:5), imagen (visor de imágenes), carpeta (reveal, sin cambiar el visor), archivo fuera del proyecto, relativa al cwd del panel (`rel.txt` desde `sub/`), y relativa a la raíz.
  - Ruta de 170 caracteres partida por wrap en tres filas (tmux): un solo enlace con tres tramos subrayados; el clic abre el archivo correcto.
  - Scrollback (rueda a modo copia de tmux) y modo copia: Ctrl+clic abre y `pane_in_mode` sigue en 1; con la misma disposición (sin redimensionar) la selección de tmux queda intacta (`selection_present`, inicio y fin idénticos). Nota: si el clic ABRE un visor nuevo el panel se redimensiona y tmux borra su selección: es del redimensionado, no del clic.
  - URL `https://example.com/a?b=1)` => URL sin `)`; URL de 135 caracteres partida por wrap => `open_url` con la URL completa; OSC 8 `https://example.org/osc8` => `open_url` del destino; todo con `AGM_TEST_URL_LOG=1` (log `enlace: open_url(...) interceptada`), SIN abrir el navegador.
  - OSC 8 en tmux 3.4 con el `agm.conf` nuevo: `client_termfeatures` incluye `hyperlinks`; sin la característica (`-b`) no llegaban.
  - Con la rejilla cambiando bajo el subrayado (`seq 1 60` por el socket propio): el subrayado se descarta.
  - Ctrl+clic con un veredicto sin caché (`fastclick`, sin espera entre down y up): abre el archivo.
- Capturas conservadas en `docs/qa/82/*.png`.

## No verificado en real
- Ruta de `pending_open` con un helper LENTO (solo el camino rápido: el veredicto llegó antes del up); FR-65 AC6 con helper lento queda cubierto por los tests de la 81.
- Intro del teclado real invalidando el cwd (el harness no teclea `/`/`.`; se probó el TTL).
- Dos rutas contiguas en filas reales de Claude Code (cubierto por test puro) y `claude` real (no se usó; el programa de ratón propio ejerce el mismo modo de ratón).
- Windows sin WSL (`LocalBackend`) no se cableó en `agm-app` (los terminales de la app siempre corren en WSL).
- Incidente de entorno: el AGCIA del usuario (maximizado) pasó al primer plano varias veces durante las pruebas; las guardas de primer plano/puntero abortaron una inyección y una captura de pantalla recogió brevemente otra ventana (borrada de inmediato; no se conserva ni se cita). El `Shot` del harness ahora aborta si la app no está en primer plano. Un buffer de edición del visor apareció modificado una vez en una sesión de pruebas (el archivo en disco no cambió; no se pudo atribuir, posible entrada del propio usuario).

## Limpieza hecha
`C:\Users\angel\dev\agm-d82*` (con `target\`), `%TEMP%\agm-d82*`, `/tmp/agm-d82`, el servidor tmux `-L agm-d82-t` y `target/` del worktree.
