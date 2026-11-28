# 82 — Enlaces de ruta: gesto Ctrl+clic en la terminal
**Objetivo:** Integrar detector (80) y resolvedor (81) en `TermView`: unión de filas por wrap, hover perezoso con Ctrl, intercepción coordinada de down/up/move para que Ctrl+clic nunca llegue a tmux/Claude Code, subrayado y cursor de mano, `TermEvent::OpenLink` hacia `tabs.rs`, OSC 8 y su configuración de tmux, y atajos/ayuda.
**Cubre:** FR-66, FR-68, FR-69 (OSC 8 y URL partida), FR-65 (AC6 en UI) · S185, S188, S189, S190.
**Referencias:** architecture §13.2 (unión, OSC 8), §13.4, §13.5; S195, S196, S197, S202; R48, R49, R54, R55.
**Dependencias:** 80, 81.
**Paralelizable con:** — (ola 2).
**Archivos a tocar:** `crates/agm-ui/src/term_view.rs`, `crates/agm-ui/src/tabs.rs` (suscripción a `TermEvent::OpenLink` → `open_at`/`open_target`/`open_url`), `tmux/agm.conf`, `crates/agm-core/src/shortcuts.rs` (ayuda/atajo), `crates/agm-core/src/termlink.rs` (solo `logical_line` si no cabe en la UI).
**Alcance — incluye:**
- `logical_line(grid, row)`: parte de la fila bajo el puntero y suma la anterior si su última celda tiene `WRAPLINE` **o** (S188/S196) su última columna es no blanca y la primera de la siguiente también; igual hacia abajo; tope 4 filas; `Vec<(fila, col)>` por carácter (celdas `WIDE_CHAR_SPACER` omitidas). Dos variantes (unida y solo la fila): vale la primera que exista (R49). Lee la rejilla visible `Line(y - display_offset)` (scrollback y modo copia).
- Estado en `TermView`: `link_hover`, `link_down`, `last_pos`, `LinkResolver` por panel (81), `pending_open` (clic con validación pendiente: si llega el veredicto y el puntero sigue en la celda ≤ 1 s, abre; si no, descarta; sin temporizador). Invalida el cwd del resolvedor al pulsar Intro (`on_key`).
- Intercepción (S195, R48): al inicio de `on_mouse_down(Left)`, tras `focus` y `gate`, si `control && !shift && !alt` ⇒ `link_down = Some(candidato | vacío)`, cierra el menú contextual si lo hay y `return` (ni `mouse_report` ni `start_selection`). En `on_mouse_up(Left)` se decide por `link_down.take()`, no por el Ctrl actual: down consumido ⇒ up consumido; si el candidato recalculado coincide y está validado, emite `OpenLink`. Un down SIN Ctrl enviado a tmux envía su up aunque entre tanto se pulsara Ctrl. En `mouse_move` con Ctrl y sin botón no se llama a `mouse_report(2)`. Extraer la decisión a una función pura `link_gate` con tabla de transiciones; respetar `down_here` de `sep_gate`.
- Hover perezoso (S190): cálculo solo en `on_mouse_move` con Ctrl y sin botón, `on_modifiers_changed` (pulsado: detecta en `last_pos`; soltado: limpia y `notify` una vez) y `mouse_down`; `cx.notify()` solo si el enlace cambia. Sin Ctrl, el movimiento solo guarda `last_pos` y limpia un hover previo. Sin foco, el subrayado aparece al primer movimiento (R55, aceptado).
- Render (S197): `paint` recibe un `Arc<Mutex<Vec<(fila,c0,c1)>>>` y pinta una línea `hairline` en la base de cada tramo con `accent.base` (sin token nuevo); `.cursor_pointer()` mientras `link_hover.is_some()`. Si el bucle de filas sucias toca una fila del hover, lo descarta; al hacer clic se vuelve a detectar y compara.
- `TermEvent::OpenLink(Target)` y su atención en `tabs.rs`; modo copia: el clic no se reenvía (ni altera la selección ni sale del modo).
- OSC 8: antes de la gramática, `cell.hyperlink()` bajo el puntero; tramo = celdas contiguas con el mismo `uri`; `http(s)` → URL, `file://` → ruta, otros → nada. `tmux/agm.conf`: `set -as terminal-features ',*:hyperlinks'` tras `if-shell` de versión ≥ 3.4, solo para el socket `-L agm`; no se reinicia ningún tmux en marcha ni se toca `~/.tmux.conf`.
- Ayuda/atajo en `agm-core::shortcuts` (Ctrl+clic abre enlace) para que el manual (83) y el test de sincronía lo recojan.
**No incluye:** abrir con Ctrl+Mayús, panel dividido o pestaña nueva; menú «Abrir enlace»/«Copiar ruta»; vista previa; resaltado permanente; configurar el modificador; mediciones (83).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Down/up/move descoordinados (R48): up huérfano a tmux, modo ratón colgado, `down_here` de `sep_gate`; Ctrl pulsado/soltado entre down y up; Ctrl+arrastre; Ctrl+Mayús+clic sigue como hoy. **Windows real**.
2. Unión espuria por la heurística de última columna (R49): cajas de TUI, tablas, dos rutas en filas contiguas.
3. Subrayado obsoleto: la rejilla cambia con el hover activo (salida continua, scroll, redimensionado); `on_modifiers_changed` sin foco (R55).
4. OSC 8 y tmux < 3.4 o servidor ya iniciado (R54); el menú contextual debe cerrarse con Ctrl+clic fuera.

**Criterios de aceptación**
- Given `mouse on` y Claude Code abierto en tmux, When Ctrl+clic sobre una ruta válida (y sobre texto que no es enlace), Then no se emite ningún informe de ratón (down, up ni move) a la PTY (captura de bytes) y no hay selección ni arrastre (FR-66 AC1; S185).
- Given la misma ruta, When clic simple, arrastre, doble/triple clic, rueda, Mayús+clic o clic derecho, Then todo se comporta como en v1.4 (FR-66 AC2/AC4 y regresión; los informes SGR siguen yendo a tmux).
- Given Ctrl mantenido sobre una ruta existente, Then se subraya el tramo (`accent.base`, hairline) y el cursor es mano; al soltar Ctrl o salir del tramo se retira sin mover el ratón (FR-66 AC3).
- Given Ctrl+rueda y Ctrl+tecla, Then siguen sin cambios (FR-66 AC4).
- Given el menú contextual abierto, When Ctrl+clic fuera, Then se cierra y no abre nada (FR-66 AC5; **verificar en Windows real**).
- Given una ruta de 120 caracteres en una terminal de 80 columnas con wrap (bajo tmux), Then es un único enlace con ambos tramos subrayados que abre el archivo correcto (FR-68 AC1).
- Given dos rutas en filas contiguas sin wrap, Then no se fusionan (FR-68 AC2); un envoltorio duro de Claude Code solo enlaza lo que cabe en una fila.
- Given el panel desplazado por la rueda, Then la ruta visible se abre igual (FR-68 AC3); en modo copia, Ctrl+clic abre sin cerrar el modo ni cambiar la selección (FR-68 AC4).
- Given `https://example.com/a?b=1)`, Then Ctrl+clic abre `https://example.com/a?b=1` en el navegador de Windows sin comprobar existencia; una URL partida por wrap se une (FR-69 AC1/AC3); `file:///etc/passwd` y `javascript:…` como texto o OSC 8 no abren navegador (FR-69 AC2).
- Given `printf` de OSC 8 con tmux ≥ 3.4 en un servidor iniciado tras el cambio, Then el destino `http(s)` del OSC 8 se usa en lugar del texto visible; sin OSC 8, el resto funciona igual (FR-69 AC4; R54).
- Given un helper lento (81), Then el frame no espera y no se subraya hasta el veredicto; un Ctrl+clic con veredicto pendiente abre si el puntero sigue en la celda ≤ 1 s (FR-65 AC6).
- Given una ruta cuyo veredicto es «no existe», Then no se subraya y Ctrl+clic no hace nada ni se reenvía (FR-65 AC2; FR-66).
- Given `agm-core::shortcuts`, Then incluye el gesto y el test de sincronía pasa.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` con `accent.base` sobre el fondo del terminal (NFR-8). NUNCA `cargo fmt`.
- Given que termina cada prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables, capturas/logs/JSON, `%TEMP%\agm-*`, el socket tmux de prueba y los archivos de prueba (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias puras de `logical_line` (WRAPLINE, última columna, cajas de TUI, tope 4, caracteres anchos), de `link_gate` (tabla completa de transiciones down/up/move con y sin Ctrl, `down_here`) y del filtro de `mouse_report`. **Windows real**, con Claude Code y tmux `mouse on` en un **socket propio** (no tocar los sockets del usuario): captura de bytes de la PTY con Ctrl+clic, clic simple, arrastre y rueda; wrap de 120 car. a 80 columnas; scrollback; modo copia; OSC 8 con `printf`; menú contextual cerrado con Ctrl+clic fuera; URL en el navegador. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 83). QA valida contra PRD §2f y architecture §13, no solo que funcione.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §13.2, §13.4, §13.5, R48, R49, R54, R55.

## 🔗 Relacionado
[[80-enlaces-detector-y-apertura]] · [[81-enlaces-stat-cwd-helper]] · [[83-cierre-v1-5-nfr]] · `docs/prd.md` §2f · `docs/architecture.md` §13
