# Story 41 — evidencias del Dev (varios terminales por carpeta, FR-28, S63; absorbe S82 / QA 40 D1 y D3)

Entorno: Windows 11, escritorio en uso (otra ventana delante, carga de host 2-31 % por la story 43 y otras compilaciones), copia propia `C:\Users\angel\dev\dev41` (BORRADA al final con `target\`, `bin\`, `run\`, `caps\`), build `--release --features test-hooks`, estado aislado (`-Root`), socket tmux `dev41t`, helper inexistente.

## Cambios
- `agm-core/layout.rs`: `Layout::add_balanced(&[(PaneId, Rect)]) -> Option<PaneId>` (pura): divide la hoja de MAYOR área (empate: la primera en recorrido) por su lado largo (ancho >= alto -> `Horizontal`), mitad y mitad, toma el foco; `None` sin cambios si `MAX_PANES`, `MAX_DEPTH` o algún lado quedaría bajo `MIN_PANE`. `split` se apoya en un `split_at` privado. Tests: reparto por lado largo, 10 terminales sin bajar de `MIN_PANE` y sin pérdida de área, falla limpio (área pequeña, vacío, tope).
- `agm-ui/term_list.rs` (módulo nuevo): `label(kind, session)` («bash 1», «claude 2», sufijo `n` de `<slug>-<n>`), `rows(tp)` (una por panel, orden de `PaneId`, activa = foco), `action_button` (D3: fondo `bg.raised`, borde `border.strong`, texto `fg.primary`, hover `bg.overlay`; solo tokens), `actions` («+» y «Abrir Claude aquí») y `column` (columna fija `widths.term_list`, fila con glifo, etiqueta, activa con marcador `accent` y `bg.raised`, clic -> `focus_pane`).
- `agm-theme`: token `widths.term_list = 176`.
- `panes.rs`: con 1 panel, «+» y «Abrir Claude aquí» en la cabecera (cualquier tipo; antes solo en bash); con >= 2, columna de lista a la derecha. `render_panes` recibe además el estado agregado de la pestaña (`tab_state`) para el glifo de las filas `claude`; nunca se casa por `pid` en reposo.
- `tabs.rs`: `add_pane(Option<Axis>, kind)` (None = `add_balanced`, con área aproximada de ventana menos árbol/lista/barras); `add_terminal()` («+», shell); `open_claude_here` también reparte equilibrado. **S82:** `Ctrl+Shift+D/E` crean shell (antes claude); el paso `split` del gancho de pruebas es shell salvo `split:h:claude`. Nuevos pasos test-hooks `plus` y `labels`. Si no cabe, aviso «no cabe otro terminal…».
- Sin sondeos ni temporizadores nuevos (NFR-6), sin campo nuevo en `state.json` (layout/`PaneState` sin cambios): los estados pre-v1.1 cargan igual (fixtures de story 40 siguen verdes). La numeración sigue siendo `pick_free_session` (menor `n` libre, no monótona; ya cubierta por `model` tests).
- No se tocó `folders.rs` ni nada del ámbito de la story 43.

## Verificaciones
- WSL `cargo test -p agm-core --lib -- --include-ignored --test-threads=1`: 244 OK (3 nuevos de `add_balanced`). Sin `--test-threads=1`, 4 tests `*_helper_real` fallan por concurrencia con otros ciclos en la misma máquina y pasan en solitario/en serie (no tocados por la story).
- `cargo test -p agm-theme` (NFR-8 contraste, NFR-9 `no_literals`): OK. `cargo deny check`: advisories/bans/licenses/sources OK. clippy: sin avisos en `layout.rs`, `term_list.rs`, `panes.rs`.
- Windows `cargo.exe test -p agm-ui -p agm-theme`: agm-ui 42 OK (nuevo `etiqueta_tipo_mas_sufijo_de_la_sesion`), theme OK.
- `scripts/check.sh` no se ejecutó completo (por pasos equivalentes arriba).

## E2E real (`bench/dev41.ps1`, salida `e2e-dev41.txt`, capturas `01…06-*.png`)
| Fase | Resultado |
|---|---|
| A) `--open` | 1 terminal, `dev41proj-0 cmd=bash`; sin columna (captura 01) |
| B) `plus` x3 | 4 sesiones tmux `dev41proj-0..3` todas bash, cwd = carpeta; log `etiquetas bash 0 \| bash 1 \| bash 2 \| bash 3*` == `tmux ls`; layout 2x2 equilibrado y lista a la derecha (captura 02) |
| C) reinicio | mismos PID y mismo orden («mismos PID: True»), lista restaurada (03) |
| focus | `focus:1` cambia la activa a `bash 1*` (04) |
| D) S82 | `split:h`, `split:v` -> shell; `claude` -> `dev41proj-6 cmd=claude`; etiqueta `claude 6` |
| E) muchos | 15 terminales (7 + 8 «+»): layout cuadriculado 4 columnas sin degenerar, 15 filas en la lista (06) |

## NFR (base = 5841198 sin cambios, new = rama; binarios alternados, `bench/gate38.ps1`, otra ventana delante; datos en `nfr/`)
| NFR | base | new | Δ |
|---|---|---|---|
| NFR-2 `--bench latency` n=200 x3, app p50 (ms) | 1,360 / 1,533 / 1,478 (media 1,457) | 1,351 / 1,457 / 1,451 (media 1,420) | −0,04 ms (límite +1; absoluto < 10 ms OK) |
| NFR-1 externo templado, p50 de 10 x3 rondas (ms) | 305 / 336 / 303 | 320 / 302 / 315 | media 315 -> 312; sin diferencia |
| NFR-6 idle 5 min x3, media % núcleo (`--cmd bash --no-tmux`) | 0,026 / 0,064 / 0,036 (media 0,042) | 0,043 / 0,031 / 0,057 (media 0,044) | +0,002 pt (límite +0,1; < 1 % OK) |

## No verificado
- Clic físico en «+», «Abrir Claude aquí» y filas (se ejercitó el mismo código por pasos de guion: `plus`, `claude`, `focus:<id>`); aspecto de los botones visto en captura, no su hover.
- NFR-1 absoluto (< 300 ms): ~302-336 ms en base Y new con host cargado; NFR-6 con 6 `claude` reales; NFR-4/7 con 10 terminales (la lista no añade paneles, pero no se midió RAM).
- Prueba con 10 terminales exactos (se hicieron 15); `×` y su confirmación son de la story 42.
- «Abrir Claude aquí» con claude real fue lanzado (captura 06 muestra el asistente de seguridad de claude en `claude 6`), no se probó conversación.
