# Story 42 — evidencias del Dev (cierre por terminal con confirmación, FR-28, S42, S63; absorbe QA 41 D1 y D2)

Entorno: Windows 11, escritorio en uso (otra ventana delante, carga de host 1-27 % por QA 43), copia propia `C:\Users\angel\dev\dev42` (BORRADA al final con `target\`, `bin\`, `run*`, `caps*`), builds `--release --features test-hooks` base (c311d22) y new (rama) con binarios alternados, estado aislado (`-Root`), sockets tmux propios (`dev42t`, `dev42c`, `qa41r` del script de RAM); no se tocó nada del ciclo QA 43.

## Cambios
- `agm-ui/term_list.rs`: «×» por fila (`term-cerrar`, `fg.muted` -> `fg.primary` con `bg.overlay` al pasar; `stop_propagation` para no activar la fila) -> `request_close_pane(id)`. **D1:** `label` muestra `n+1` del sufijo tmux (`bash 1`, `claude 2`); el nombre de sesión no cambia.
- `agm-ui/tabs.rs`:
  - `request_close_pane(id)`: con un solo terminal = `request_close` de la pestaña; panel muerto (`dead_in_tmux`) o «No volver a preguntar» activo = cierre directo; si no, `fg(&[sesión])` en segundo plano (`checking`, el hilo de UI no espera a `wsl.exe`) y, con un proceso distinto del shell (o sin poder saberlo), diálogo S42 variante «terminal» (`CloseConfirm.pane`; título «¿Cerrar el terminal «bash 2»?»; casilla compartida con el cierre de pestaña). Al volver la consulta se revalida que el panel siga existiendo con la misma sesión.
  - `close_pane` -> `close_pane_at(pestaña, id)`: mata SOLO esa sesión vía `sessions::close_sessions` (el `KillTracker` reserva el nombre hasta confirmar el `kill-session`; `used_sessions` ya lo excluye, así que el `n` se reutiliza solo tras el kill). Si al confirmar quedó un solo terminal, confirmar = cerrar la pestaña.
  - `Ctrl+Shift+X` con varios terminales pasa por el mismo camino confirmado (antes mataba sin preguntar); con uno conserva su aviso. Cerrar pestaña/ventana, `Ctrl+Shift+K` y `Ctrl+Shift+W` no cambian.
  - **D2:** «+» (`axis == None`) solo comprueba `len < MAX_PANES` (`can_add`); `add_balanced` elige la hoja y ya respeta `MAX_DEPTH`/`MIN_PANE`. La división con eje explícito sigue usando `can_split()` de la hoja enfocada. Test `mas_no_se_rechaza_por_la_profundidad_de_la_hoja_enfocada`.
  - Paso test-hooks nuevo `closepanereq[:id]` («×» de la fila); `closepane` sigue siendo directo.
- Sin campos nuevos en `state.json`, sin sondeos ni temporizadores nuevos, solo tokens existentes (`no_literals` OK).

## Verificaciones automáticas
| Comprobación | Resultado |
|---|---|
| WSL `agm-core --lib -- --include-ignored --test-threads=1` (tras `cargo build -p agm-helper`) | 244 OK |
| `agm-theme` (NFR-8 contraste, NFR-9 `no_literals`) / `cargo deny check` | 10 + 8 OK / advisories, bans, licenses, sources OK |
| Windows `cargo.exe test -p agm-ui -p agm-theme` | `agm-ui` 43 OK (nuevos: `etiqueta_…` ajustado a n+1, `mas_no_se_rechaza_…`) |
| Windows `cargo.exe clippy -p agm-ui` | solo avisos preexistentes (`tabs.rs` 44-83); ninguno en `term_list.rs` ni en las líneas nuevas |
| `scripts/check.sh` | no completo; por pasos equivalentes (arriba) |

## E2E real (`bench/dev42.ps1` -> `e2e-dev42.txt`; `bench/click42.ps1` -> `click-dev42.txt`)
| Fase | Resultado |
|---|---|
| A | 3 terminales `dev42proj-0..2`; el `-1` con `sleep 900` en primer plano (`cmd=sleep`) |
| B «×» al ocupado | diálogo S42 «¿Cerrar el terminal «bash 2»?» con «Tiene en ejecución sleep» (`01-dialogo-terminal.png`); Esc/Cancelar: las 3 sesiones siguen con los mismos PID |
| C confirmar | mata SOLO `dev42proj-1`; `-0` y `-2` conservan PID; etiquetas `bash 1 \| bash 3`, foco al vecino (`02-tras-cerrar.png`) |
| D «×» a un shell ocioso | «en el shell; sin confirmación», cierra directo, solo esa sesión |
| E «×» del último | = cerrar pestaña (`pestaña cerrada … kill=[…-0]`), tmux sin sesiones |
| F carrera (cerrar y «+» a 300 ms, dos veces) | 0 nombres vivos duplicados; los nombres reutilizados llevan PID nuevo (kill confirmado antes) y los demás conservan PID |
| G cierre y reapertura | «mismos PID: True» |
| Clic FÍSICO (`mouse_event`) | «×» de la fila 2 -> diálogo (`k1`), clic en Cancelar -> sigue vivo (`k2`), «×» + «Cerrar y terminar» -> solo muere `-1` (`k3`), «×» de la fila 1 ociosa -> cierra sin diálogo (`k4`) |

## NFR (base = c311d22 sin los cambios, new = rama; binarios alternados, `bench/gate38.ps1`, otra ventana delante; datos en `nfr/`)
| NFR | base | new | Δ |
|---|---|---|---|
| NFR-4 RAM, 10 terminales reales con tmux, 60 s en reposo, 2 corridas alternadas: Private WS árbol de 51 procesos (MB) | 204,5 / 204,1 | 204,7 / 204,6 | +0,4 MB (límite NFR-10 +10); absoluto ~204 MB: > 150 (Pasa) pero ≤ 250 (Marginal), igual que la base (el árbol incluye `wsl.exe`/`conhost`/`OpenConsole` por panel) |
| NFR-2 `--bench latency` n=200 x3, app p50 (ms) | 1,277 / 0,974 / 2,093 (media 1,448) | 0,917 / 1,082 / 0,922 (media 0,974) | −0,47 ms (límite +1; absoluto < 10 ms) |
| NFR-1 externo templado, mediana de 10 por ronda x3 (ms) | 327,5 / 310,1 / 316,7 (media 318,1) | 329,7 / 316,5 / 306,6 (media 317,6) | −0,5 ms (límite +5); absoluto > 300 en ambos (host cargado) |
| NFR-6 idle 5 min x3, media % núcleo (`--cmd bash --no-tmux`) | 0,177 / 0,124 / 0,188 (media 0,163) | 0,182 / 0,123 / 0,117 (media 0,141) | −0,02 pt (límite +0,1; < 1 %) |
| NFR-7 restauración con 10 terminales | no se midió el tiempo; las 10 sesiones se reengancharon en cada medición de RAM y la reapertura conserva PID (fase G) | | |

## No verificado
- NFR-1 absoluto (< 300 ms): ~318 ms en base Y new con host cargado (mismo hallazgo que 40/41); mide CreateProcess -> ventana externa.
- NFR-6 con 6 `claude` reales (se usó `--cmd bash --no-tmux`, idéntico en ambos binarios); NFR-7 cronometrado con 10 terminales.
- Diálogo con `claude` real en primer plano (se probó con `sleep` como proceso distinto del shell: mismo camino; la frase «claude --continue» solo aparece con un panel `claude`); panel muerto cerrado desde la UI (`dead_in_tmux` -> directo; no se forzó un panel muerto); camino `unknown` (fallo de `fg`).
- El «×» sin hover verificado visualmente (solo capturas en reposo); `Ctrl+Shift+X` confirmado por código, no por teclado físico.
- La carrera cerrar+«+» no puede forzarse con un `kill-session` lento en la app real; esa invariante (nombre reservado hasta el kill) la cubren los tests de `sessions.rs` (story 19).

## Limpieza (CLAUDE.md)
Capturas, logs y JSON traídos a `docs/qa/42/` antes de cualquier `rsync --delete`. Borrados al terminar: `C:\Users\angel\dev\dev42` completo (con `target\`, `bin\`, `run*`, `caps*`, `nfr*`), `%TEMP%\agm-*` creados por estas pruebas, sockets tmux `dev42t`, `dev42c`, `qa41r` y `/tmp/dev42*`, y el `target/` del worktree WSL.
