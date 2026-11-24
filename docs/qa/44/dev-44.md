# Informe del Dev — story 44 (menú «Archivo»: favoritas, recientes y «Abrir carpeta…», FR-29/30/27, S57/S70/S71/S81)

Rama `worktree-agent-ae27bd98d29377fd0` (base `a55f1f6`; stories 39, 40, 41 y 43 ya fusionadas). Merge previo comprobado: WSL `agm-core --lib` 255 OK y `agm-ui` 42 OK antes de tocar nada; no hizo falta commit `fix(merge)`.

## Qué se hizo
- `agm-core::file_menu` (nuevo, puro, con tests): filas del menú (`rows`), navegación que salta cabeceras (`step`/`first`/`same_row`), nombre a mostrar, comandos de la paleta (`commands`, `filter` ≤ 8, sin acentos ni mayúsculas).
- `window_frame::titlebar` recibe un `FileButton`: botón «Archivo» `flex_none` ENTRE la marca y el `div` con `window_control_area(Drag)` (fuera de la zona de arrastre); el desplegable cuelga del botón con `deferred`.
- `tabs.rs`: desplegable propio (`bg.overlay`, borde `default`, sombra `level1`, `occlude`) con `ModalGuard` mientras está abierto: «Abrir carpeta…», «Abrir Claude aquí» (QA 40 D2), Favoritas (★ quita) y Recientes (☆/★ y × por fila, «Borrar recientes»), filas inexistentes tachadas en `fg.muted` + etiqueta «no existe» (existencia en lote por `ExistCache` en segundo plano, `WorkspaceConfig.exists`). Apertura: clic, `Ctrl+Shift+O` y `Alt+F` solo con el foco fuera del terminal (S81; en el terminal no se consume y llega a readline). Dentro: flechas, Inicio/Fin, Enter, Esc, Supr (quita), Espacio (★); clic fuera cierra (clic en la propia barra, pestañas o terminal incluidos). Clic o Enter sobre una carpeta = `open_or_focus`.
- `pick_folder(focus_existing)`: `gate.block()` mientras espera el selector nativo (`IFileOpenDialog` vía `prompt_for_paths`), foco devuelto con reintentos al volver (`focus_now` ahora cubre también el terminal); cancelar no hace nada. `Ctrl+Shift+T` y «+» siguen abriendo pestaña nueva; el menú enfoca la existente.
- Paleta: prefijo `>` ⇒ fuente `Commands` («Abrir Claude aquí», «Nuevo terminal», «Fijar/Quitar carpeta como favorita», «Borrar recientes»); `PaletteEvent::Command`. No se hizo el reuso opcional en el estado vacío `NoProjects`.
- Tokens nuevos en `agm-theme`: `widths.menu`, `widths.menu_name`, `heights.menu_max` (sin pares de contraste nuevos: solo `fg.*`/`accent.text`/`selection` sobre `bg.overlay`).
- Absorbido de QA 43: **D1** `to_wsl` rechaza UNC que no son de WSL y `norm_linux` resuelve `..` (afecta a `key()` y a la apertura); **D2** `FolderStore::flush()` en `on_window_should_close`; **D4** `--open` en sesión persistente hace `touch` (en `resolve_launch`, con flush).
- Ganchos `test-hooks`: pasos `menu`, `menustate`, `pin:`/`unpin:`; log `menu archivo: abierto/cerrado/inexistentes` y `selector de carpeta: abierto/cerrado`.
- Bench: `bench/e2e44.ps1` (ratón y teclado REALES), `bench/gate44.ps1`, `bench/idle44.ps1`.

## Verificaciones
| Comprobación | Resultado |
|---|---|
| WSL `agm-core --lib -- --include-ignored` | 271 OK (nuevos: `file_menu` 9, `folders` D1/D2, `model` D1) |
| WSL helper/proto/tree, `dead_pane`, `qa24_respawn`, `panel_driver`, `no_console_window`, `tree_order_prop`, `agm-theme` (NFR-8/9, `no_literals`), `agm-ui` (42) | OK |
| `cargo deny check` | OK |
| clippy `agm-core`/`agm-ui` (WSL y Windows) | sin avisos en lo nuevo (arreglados `too_many_arguments` y `type_complexity`); quedan los preexistentes |
| Windows `cargo.exe test` agm-core lib (254 + 14 ign.), agm-ui 42, agm-theme, `wsl_hostile` 12, `no_console_window` | OK |
| e2e `bench/e2e44.ps1` (build release `--features test-hooks`, Windows + WSL real; `docs/qa/44/e2e44.txt`) | TODO OK, 55 comprobaciones |

### e2e con entrada real (resumen)
- A: clic en «Archivo» abre; Esc, Ctrl+Shift+O, segundo clic, clic fuera (terminal, zona de arrastre, barra de pestañas) cierran; el texto escrito con el menú abierto NO llega al terminal; tras cerrar, el terminal recibe texto.
- B: con foco en el terminal Alt+F NO abre y `forward-word` de readline actúa (`holax mundo`); con foco en el árbol Alt+F abre y cierra.
- C: inexistente detectada; Enter en favorita abre su pestaña; reabrir enfoca sin duplicar; ☆/★/× por clic y Espacio/Supr por teclado persisten en `folders.json` sin cerrar el menú; clic en una reciente abierta la enfoca; «Borrar recientes» conserva favoritas.
- D: «Abrir carpeta…» abre el selector nativo; cancelar no hace nada y el foco vuelve al terminal; elegir carpeta nueva abre pestaña y entra en recientes; elegir una abierta la enfoca.
- E (story 38 sin regresión): doble clic maximiza/restaura (mismo tamaño), arrastrar la barra mueve la ventana, arrastrar desde «Archivo» NO la mueve, botones maximizar/restaurar/minimizar OK.
- F: paleta `>`: fijar, nuevo terminal y quitar favorita. G: «Abrir Claude aquí» del menú crea panel; listas idénticas tras cerrar y reiniciar. D4 verificado al arrancar con `--open`.
- Capturas en `docs/qa/44/*.png` (base, menú, atenuada, paleta de comandos, maximizada, tras reinicio…).

## Cifras NFR (base = `a55f1f6`, new = rama; release, alternados, otra ventana delante, host 0-27 %; JSON en `docs/qa/44/gate-json`)
| Puerta | Base | Nuevo | Δ / límite |
|---|---|---|---|
| NFR-2 `--bench latency` n=200 × 5, app p50 (ms) | 1,342 1,169 1,178 1,197 1,169 (mediana 1,178) | 1,342 1,359 1,203 1,116 1,125 (mediana 1,203) | +0,025 ms (≤ +1; < 10: cumple) |
| NFR-1 `startup` templado, 5 rondas × 10, p50 (ms) | 309,3 295,7 316,1 299,7 311,5 (mediana 309,3) | 304,4 303,2 308,2 313,2 305,7 (mediana 305,7) | −3,6 ms (≤ 5: cumple en diferencia) |
| NFR-6 idle 6 `claude`, 5 min, n=3, % núcleo medio | 0,052 0,130 0,120 (media 0,101) | 0,078 0,068 0,083 (media 0,076) | −0,025 pt (≤ 0,1; < 1 %: cumple) |

Salvedad NFR-1: el valor ABSOLUTO (~306-309 ms de ventana) supera 300 ms en AMBOS binarios con el host cargado y otra ventana delante (igual que en QA 43); no es regresión (Δ ≤ 0) pero el umbral absoluto sigue pendiente de medir con el host quieto. El menú no crea nada al arrancar (solo `file_menu: None`) y sin temporizadores ni animación en reposo.

## Decisiones / observaciones
- `to_wsl` rechaza todo lo que empiece por `//` (UNC no WSL), incluido un camino Linux `//x`, que es no estándar; `..` se resuelve de forma léxica (no sigue enlaces simbólicos).
- La paleta sigue exigiendo árbol de archivos para abrirse (`Ctrl+Shift+P`), por lo que `>` no está disponible en una pestaña cuyo árbol aún no se mostró ni sin pestañas.
- Con barra nativa (`AGM_TITLEBAR=native`) no hay botón; `Ctrl+Shift+O`/`Alt+F` abren el menú en la esquina superior izquierda.
- Un clic en una carpeta inexistente deja el aviso habitual de `open_folder` en la barra de pestañas (sin error) y puede quitarse con × o Supr.
- Lección de proceso: `rsync -a` de `sync-win.sh` conserva fechas antiguas y cargo no recompila si el binario base es más nuevo; hay que `touch` los `.rs` al reutilizar la misma copia para base y nuevo.

## No verificado
- NFR-1 absoluto < 300 ms (host quieto); escala de pantalla ≠ 100 % (coordenadas del e2e a 100 %); Snap Layouts del botón maximizar (no tocado); los 8 px superiores del botón «Archivo» redimensionan (heredado de la story 38, no probado a mano).
- `scripts/check.sh` íntegro no se ejecutó (usa la copia `agm`); se hicieron sus pasos por separado.

## Limpieza
Borrados: `C:\Users\angel\dev\dev44` (con `target\`), `dev44bin`, `dev44-run`, `dev44-caps`, `dev44-gate`, `dev44-idle`; `%TEMP%\agm-*` creados por mis dos ejecuciones de tests de Windows (únicos presentes, sufijos de PID 100672 y 135648, borrados por ese sufijo); sockets tmux `dev44e/i/s/l/t` y `/tmp/dev44*`; `target/` del worktree WSL. No quedan Monitors ni procesos en segundo plano míos. No se tocó `dev42` ni `PROJECT-STATE.md`.
