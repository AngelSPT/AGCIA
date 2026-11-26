# Resultados de cierre de v1.4 (story 79)

2026-11-26, máquina de destino (S1). **Base = v1.3** (master `35832b7`, commit de la instalación de v1.3; release compilado desde ese commit, **no** el ejecutable instalado) frente a **v1.4** (HEAD de la rama de la 79), builds **release sin ganchos de test**, compilados en secuencia en una única copia de Windows (`C:\Users\angel\dev\agm-d79`, borrada al final) y ejecutados desde `%TEMP%\agm-d79-{base,new}`, **alternados** (base/nuevo/base/nuevo…). Estado, `LOCALAPPDATA` y sockets tmux propios (`agm-d79-*`); `claude` real en los escenarios de 6 y 10 paneles. **Ninguna medición inyecta teclas ni ratón**: los escenarios de v1.4 se conducen con `AGM_TEST_SCRIPT` (solo con `--features test-hooks`) y `tmux send-keys` a mis propias sesiones; las capturas son `PrintWindow`. Host: el usuario trabajando (sin `wsl --shutdown`; frío real no medido). La app de prueba toma el primer plano al arrancar, como en la 66/75.

Scripts: `bench/s79-run.ps1` (NFR-1/2/4/6/7 y `noconsole`, con `s79-cierre.ps1` y `s79-idle.ps1`, copias de `s75-*` con sockets `agm-d79-*`), `bench/s79-v14.ps1` (lo propio de v1.4: reposo con 1 000 seleccionados, Ctrl+A / Mayús+clic con 5 000 y 50 000 filas, mover y borrar 2 000 archivos, NFR-5 con selección) y `throughput.ps1` (NFR-5). JSON, capturas y logs en `bench/results/v1-4/` (`logs/nfr.log`, `logs/v14-idle.log`, `logs/nfr5.log`, `logs/check.log`).

> **Helper usado.** Como en la 75, los release sin `test-hooks` **ignoran `AGM_HELPER_BIN`**: base y nuevo usaron el **helper instalado del usuario** (anterior a v1.4: sin `keep_going`). Lo que depende del helper nuevo (lotes con fallos parciales, borrar/mover 2 000) se midió con un **release `--features test-hooks`** (`%TEMP%\agm-d79-hooks`) y el helper release de esta rama (`AGM_HELPER_BIN=/tmp/agm-d79/agm-helper`). Los ganchos añaden pasos nuevos de selección y lotes (`selall`, `selclear`, `selclick:<ruta>[:ctrl|shift|ctrlshift]`, `selstate`, `seldelete`, `seldrop:<dir>[:copy]`, `treedlg:<n>`; `TreeView::script_sel`) y registran el tiempo de cada acción y del pintado siguiente; no existen en el release.

## 1. NFR antes (v1.3) / después (v1.4)

| NFR | Objetivo | v1.3 (base, hoy) | v1.4 (hoy) | Veredicto | JSON |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles `claude`, 10 templados × 4 rondas alternadas («ventana visible que responde») | < 300 ms p50 | p50 por ronda 241,8 / 258,5 / 245,1 / 246,9 → media **248,1** | 240,6 / 228,9 / 240,5 / 258,6 → media **242,1** | **Pasa** (−6 ms). «ready» 330,0 → 320,0 y primer fotograma interno 307,9 → 297,8: sin regresión. Ambas ~40 ms por encima de la 75 (210): deriva del host de hoy, igual en base y nuevo | `agm-none-startup-s79-{base,new}-r{1..4}-mvp10` |
| NFR-2 latencia (`--bench latency`, n=200 × 5; «total») | < 10 ms | 1,511 / 1,586 / 1,443 / 1,601 / 1,514 → **1,531** | 1,471 / 1,561 / 1,580 / 1,602 / 1,540 → **1,551** | **Pasa** (+0,02 ms). Parte app: 1,021 → 1,037 | `agm-none-latency-s79-{base,new}-r{1..5}` |
| NFR-6 CPU reposo, 6 `claude`, 5 min, n=3 alternado | < 1 % de núcleo | media 0,026 / 0,057 / 0,031 %, p95 0,147 / 0,294 / 0,147 (`wakeups=0`, renders constantes) | 0,026 / 0,088 / 0,026 %, p95 0,147 / 0,297 / 0,148 (`wakeups=0`) | **Pasa**. La ronda 2 sube en las dos variantes (host en uso a esa hora); 0 wakeups en las 6 | `agm-none-idle-s79-{base,new}-r{1..3}-claude6-run1` |
| NFR-4 RAM 10 paneles `claude` (Private WS, 60 s) × 4 | < 150 MB | 197,3 / 196,8 / 197,2 / 197,0 → **197,1 MB** | 196,8 / 197,0 / 197,0 / 197,2 → **197,0 MB** | **Marginal (absoluto)**, igual que v1.3 (197,3 en la 75) | `agm-none-ram-10-s79-{base,new}-r{1..4}-mvp10` |
| NFR-10 RAM frente a v1.3, mismos paneles | no subir > 10 MB | — | **−0,1 MB** | **Pasa** | ídem |
| NFR-7 restauración de 10 paneles (5 reaperturas + `kill-server`, × 4) | < 2 s | p50 2234 / 2238 / 2249 / 2208 → media **2232 ms** | 2233 / 2296 / 2190 / 2191 → media **2228 ms** (p95 2324–2493; 10/10 `claude`, mismos PID) | **Sin regresión (−4 ms), pero NO cumple < 2 s hoy**: tanto v1.3 como v1.4 miden ~2,23 s (la 75 midió 1,34 s con el mismo binario base). Es deriva del host (WSL/disco de hoy), idéntica en las dos variantes; no es de v1.4. Repetir con el host en reposo (E1 de §5) | `agm-none-restore-s79-{base,new}-r{1..4}` |
| NFR-5 salida masiva con tmux (`cat` 100 MB y `seq`, n=3), con el árbol con **todo seleccionado** frente a sin selección (release `test-hooks`, mismo helper) | ≥ 60 fps y p99 de frame < 16,7 ms | control (sin selección): cat 160,5 fps, p99 11,58 ms, 8,7 MB/s; seq 175,3 fps, p99 9,98 ms | con selección (`selall`, 223 filas): cat 165,0 fps, p99 11,95 ms, 9,5 MB/s; seq 152,9 fps, p99 12,77 ms | **Pasa** (cifras en la banda de v1.3: 138–167 fps, p99 11,3–13,5 ms). La selección no tiene coste apreciable con salida masiva (en `seq` −13 % de fps y p99 +2,8 ms con n=3, dentro de la banda de v1.3 y muy por encima de 60 fps); el árbol con selección no se repinta con la salida del terminal | `agm-none-throughput-{cat,seq}-tmux-s79-{sel,ctl}` |
| FR-32 sin consolas (`noconsole.ps1`, 30 s) | 0 ventanas | — | cold **0**, killhelper **0**, 0 ajenas | **Pasa** | `noconsole-s79-{cold,killhelper}` |

## 2. Mediciones propias de v1.4 (FR-64) — `s79-v14.ps1`

### 2.1 Reposo con 1 000 elementos seleccionados (S176) — `-What idle`
Escenario: 1 pestaña con **6 terminales bash con historial** (`seq 1 3000` a los 22 s), **árbol de 1 500 archivos** y, en la variante «sel», `Clic` en el primero + `Mayús+clic` en el 1 000.º (**1 000 seleccionados**, `selclick` por `AGM_TEST_SCRIPT`); 60 s de asentamiento y 5 min de medida (release `test-hooks`, helper nuevo). Control idéntico sin selección.

| Variante | CPU media (árbol de procesos) | renders en 5 min | wakeups en 5 min | JSON |
|---|---|---|---|---|
| control (sin selección) | 0,036 % (p95 0,148) | +21 | **0** | `agm-none-idle-s79idle-ctl` |
| **1 000 seleccionados** | 0,036 % (p95 0,243) | +19 | **0** | `agm-none-idle-s79idle-sel1000` |

**Pasa**: CPU < 1 %, **0 wakeups** y renders iguales a los del control (los ~20 son el reloj de tmux de las terminales, no periódicos del árbol); la selección no añade temporizadores ni sondeo (S176). El p95 más alto de «sel» es una muestra de 10 s (la media y los segundos de CPU totales, 0,109 s, son idénticos).

### 2.2 Ctrl+A, Mayús+clic de extremo a extremo y limpiar (R44) — `-What sel`
Árbol de 5 000 y de 50 000 archivos planos en una carpeta WSL (todas visibles). Cinco repeticiones de: `Ctrl+A`, limpiar, clic en la primera, `Mayús+clic` en la última (extremo a extremo), `Ctrl+clic` en la del medio, limpiar. «Operación» = tiempo del modelo de selección dentro de la app; «pintado» = de la acción al primer pintado de filas; «construir filas» = coste de la lista virtualizada (solo las visibles). **UI**: ping `WM_NULL` continuo (≈ 4 800 pings por prueba).

| Filas | Ctrl+A (máx.) | Mayús+clic extremo a extremo (máx.) | Limpiar (máx.) | Ctrl+clic / clic (máx.) | Acción → pintado (máx.) | Construir filas (máx.) | Ping UI máx. / > 50 ms |
|---|---|---|---|---|---|---|---|
| 5 000 | **0,60 ms** | 0,24 ms | 0,08 ms | 0,004 ms | 0,56 ms | 4,2 ms | 0,47 ms / 0 |
| 50 000 | **2,73 ms** | 2,08 ms | 1,08 ms | 0,003 ms | 0,35 ms | 5,1 ms | 1,18 ms / 0 |

**Pasa con mucho margen** (< 50 ms de trabajo por frame: peor caso 2,7 + 5,1 ms). **No hace falta el plan B `All{except}`** de §12 (R44): el conjunto de rutas basta incluso con 50 000 filas. Sin bloqueo de UI (ping máx. 1,2 ms). Capturas: `bench/results/v1-4/s79-sel5000-h1.png`, `s79-sel50000-h1.png`.

### 2.3 Mover y borrar 2 000 archivos con la UI respondiendo — `-What ops` / `opswin`
Archivos propios `agm-d79-NNNNN.txt` (vacíos) en `src/`; `selclick` primero + `selclick:…:shift` último (2 000 seleccionados), `seldrop:dest` (mover; el mismo plan que arrastrar), la selección pasa a los destinos, se vuelve a seleccionar el rango y `seldelete` + `treedlg:1` (eliminar). Raíz **WSL** `/tmp/agm-d79/ops` (borrado definitivo: no se usó la Papelera del usuario). Ping de UI continuo durante todo el escenario; helper nuevo.

**Hallazgo y arreglo en esta story.** La primera medición (`s79-ops-h1`, `-h2`) dio **parones de UI de 840–852 ms** justo al soltar y al pedir la confirmación de borrado: `treeops::reduce_rels` (regla del ancestro de `plan_drop_many`/`plan_delete_many`) comparaba cada par de elementos con `under` (O(n²) con dos `format!` por par) **en el hilo de UI**; con 5 000 serían ~5 s. Arreglo (commit «dev(79): reduce_rels O(n·profundidad)…»): conjunto de rutas y recorrido de ancestros (misma semántica; test `s79_reduce_rels_equivale_a_la_comparacion_por_pares_y_escala` contra la versión original y 20 000 elementos < 500 ms) y `ask_delete` con un índice por ruta en vez de una búsqueda lineal por elemento.

| Prueba | Mover 2 000 | Borrar 2 000 | Ping UI máx. | Pings > 50 ms | JSON |
|---|---|---|---|---|---|
| WSL, **antes** del arreglo | parón de 840–870 ms al soltar | parón 852 ms al abrir el diálogo | **872 ms** (h1) / 852 ms (h2) | 2 (h1) / 3 (h2) | `s79-ops-h1`, `h2` |
| WSL, 2 000, después | 0,6 s (1 paso, `Moviendo OK 2000`) | 0,6 s (`Eliminando OK 2000`) | **11,2 ms** | 0 | `s79-ops-h3` |
| WSL, 5 000, después | 3,6 s | 3,9 s | **34,0 ms** | 0 | `s79-ops-h3-5000` |
| **Windows** (NTFS), 2 000, mover | 4,9 s | — (iría a la Papelera: no medido, E4) | 975 ms en la 1.ª ventana (arranque) y 93 ms durante el mover; **10,8 ms** y 0 > 50 ms en la repetición | 2 / 0 | `s79-opswin-h3`, `h4` |

Consistente: 2 000 movidos y 2 000 borrados, `src/` y `dest/` vacíos al final, un único diálogo con «Eliminar 2000 elementos», selección de 1 tras borrar. El hilo de UI queda libre mientras corre la operación en `OpsRunner` (CPU de la app 0,7 s en todo el escenario de 90 s). Los parones puntuales de la prueba de Windows (E3 de §5) no se reprodujeron.

### 2.4 NFR-5 con el árbol con selección
Ver fila de NFR-5 en §1 (`s79-v14.ps1 -What nfr5`: `throughput.ps1` con `AGM_TEST_SCRIPT=…selall…`; el log de la app confirma `223 seleccionadas` durante el `cat`/`seq`). El paso `nop` del arnés viejo no existe (`paso desconocido nop` en el log): inocuo.

## 3. `scripts/check.sh` y calidad

- `bash scripts/check.sh` (`AGM_WIN_DST=/mnt/c/Users/angel/dev/agm-d79`) con **todos los cambios de la 79**: **EXIT 0 a la primera** (build Windows del workspace, build WSL de helper/proto, tests WSL de helper/proto/tree y `agm-core --lib -- --include-ignored` —486 tests, 0 fallos—, `dead_pane`, `qa24_respawn`, `panel_driver`, contraste y `no_literals` de `agm-theme` (NFR-8/9; sin tokens nuevos), `agm-theme` sin dependencias, `agm-core` sin gpui, `cargo deny`: advisories/bans/licenses/sources ok). Log: `bench/results/v1-4/logs/check.log`.
- `cargo test -p agm-ui --lib` (WSL): **86 passed** (incluye la sincronía registro↔manual y la comprobación nueva `el_manual_documenta_la_multiseleccion_y_los_lotes_de_v1_4`).
- **Clippy** (`cargo clippy -p agm-core -p agm-ui --lib --tests --features agm-ui/test-hooks`, WSL): **0 avisos nuevos** en lo tocado (`treeops.rs`, `tree_view.rs`, `tree_view/ops.rs`, `manual_view.rs`, `tabs.rs`); solo los preexistentes (`NameInput::set_text` sin usar con `test-hooks`, «very complex type» de `tabs.rs`). Nota: `cargo clippy --all-targets` en Linux falla en el ejemplo `remote` de `agm-core` (`agm_core::conpty` es solo Windows), preexistente.
- **Manual y registro de atajos**: `docs/manual-usuario.md` pasa a «versión 1.4»; la selección múltiple, el menú de lote y el arrastre ya los documentaron las stories 76–78; la 79 añade el apartado **«Operaciones en bloque: límites y avisos»** (qué cuenta como selección —solo filas visibles—, progreso y botón «Cancelar» con «Cancelado: K de N», cortar/pegar entre proyectos y enlaces simbólicos, Papelera frente a borrado definitivo, helper antiguo «K de N completados; se detuvo», 256 rutas a una terminal y arrastre al Explorador solo copia y solo al salir de la ventana) y una entrada de «Solución de problemas» para el helper anterior a la 1.4. El registro `agm-core::shortcuts` ya incluye Ctrl+A, Mayús+↑/↓, Ctrl+clic, Mayús+clic y Esc del árbol (story 76) y Ctrl+C/X/V/Supr para lotes (78): **0 atajos faltantes**; los tests de sincronía pasan.

## 4. FR-58…64: estado de cada AC

Leyenda: **OK** = verificado con evidencia en el informe QA/Dev indicado (e2e en Windows real con entrada inyectada a la ventana propia salvo que se diga otra cosa); **manual pendiente** = no se pudo verificar sin el usuario (checklist §7). Los AC numerados siguen `docs/prd.md` §2e.

| FR | Story / evidencia | AC | Estado |
|---|---|---|---|
| FR-58 modelo y gestos | 76 (`docs/qa/76.md`, `docs/qa/76/*.png`) | (1) modelo puro, 8 combinaciones con ancla y rangos invertidos | **OK** (`agm-core::treesel`, tests) |
| | | (2) Ctrl+clic ×3 → 3; otra vez en uno → 2 | **OK** (QA 76 en Windows real) |
| | | (3) Mayús+clic tras Ctrl+clic usa el último ancla | **OK** (QA 76) |
| | | (4) Esc con varios → 0 resaltados | **OK** (QA 76; barra de foco conservada) |
| | | (5) Ctrl+clic/Mayús+clic no emiten `OpenFile` | **OK** (QA 76: el editor sigue en a.txt) |
| | | (6) Ctrl+A/Esc con foco en terminal/editor no tocan el árbol | **OK** (QA 76; selección atenuada). **Con el editor con foco: manual pendiente** |
| FR-59 mover/copiar en bloque | 77 (`docs/qa/77.md`), 78 (`docs/qa/78.md`, `78/dev.md`) | (1) 3 archivos + 1 carpeta a otra carpeta → mueve (hash); con Ctrl copia | **OK** (Dev 78 arrastre de 3; QA 78 con Ctrl, md5) |
| | | (2) cortar 5 y pegar en otro proyecto WSL↔Windows borra el origen solo tras copiar bien | **OK parcial** (QA 78: 3 WSL→Windows y 2 Windows→WSL con uno bloqueado; `copied_flags` por nombre; **enlaces WSL↔Windows y 5 elementos: manual pendiente**) |
| | | (3) pegar en el Explorador deja copias idénticas | **OK** (QA 78 HDROP de 1 y 5, hash idéntico). **Papelera/UNC WSL con 1, 5 y 200: manual pendiente** |
| | | (4) soltar en la carpeta que ya los contiene o sobre un elemento del lote no hace nada | **OK** (Dev 78; `drop_admits` con test) |
| | | (5) un conflicto = una sola pregunta | **OK** (tests 77; Dev 78) |
| | | (6) la selección pasa a los destinos | **OK** (Dev 78; QA 78) |
| FR-60 borrado en bloque | 77, 78 | (1) carpeta + 2 hijos → «1 elemento», sin error | **OK** (tests `reduce_rels`/`minimal_roots`; §2.3 con los arreglos de la 79) |
| | | (2) cancelar el diálogo no toca nada | **OK** (Dev 78) |
| | | (3) 4 archivos en Windows a la papelera de una vez | **OK** (Dev 78: 3 a la Papelera de una llamada, `agm-d78-*`). **Papelera real con 4 y con 2 000: manual pendiente** |
| | | (4) foco a la fila siguiente y selección de 1 | **OK** (Dev 78; §2.3: `seleccionadas=1`) |
| | | (5) archivo abierto del lote se cierra/avisa | **OK** (Dev 78: el editor del archivo abierto se cierra) |
| FR-61 menú de lote | 78 | (1) 3 seleccionados, clic derecho en uno: selección intacta, Renombrar deshabilitado | **OK** (Dev 78; QA 78: «Eliminar 2 elementos») |
| | | (2) clic derecho fuera de la selección: queda solo esa | **OK** (Dev 78) |
| | | (3) Eliminar del menú = Supr | **OK** (QA 78) |
| | | (4) F2 con varios no hace nada | **OK** (QA 76; Dev 78) |
| FR-62 coherencia y errores | 76, 77, 78 | (1) borrado externo de 2 de 5 → 3 seleccionados | **OK** (QA 76) |
| | | (2) colapsar deselecciona los ocultos | **OK** (tests + QA 76; hallazgo menor sobre carpeta foco documentado) |
| | | (3) mover 5 con 1 bloqueado → informe «K de N» y 1 seleccionado | **OK** (QA 78: archivo bloqueado; con helper antiguo degrada a «se detuvo») |
| | | (4) cancelar a mitad deja el árbol consistente | **OK** (tests 77 «Cancelado: K de N»). **Cancelar un lote real a mitad en Windows: manual pendiente** |
| | | (5) elementos filtrados por `.gitignore` se podan | **OK** (poda tras refresco, tests) |
| FR-63 ámbito, rutas y arrastre | 76, 78 | (1) 3 archivos a un shell WSL → 3 rutas válidas en una línea sin Intro; carpeta+hijo = carpeta | **OK** (Dev 78; `cap_drop` 256 con test) |
| | | (2) nombres hostiles sin inyección | **OK** (tests existentes de `termpaste`; no repetido en el e2e) |
| | | (3) cambiar de pestaña y volver conserva la selección de cada una | **Por código** (un `TreeView`/`Selection` por pestaña, QA 76); **ámbito con dos pestañas: manual pendiente** (el «+» abre el selector nativo) |
| | | (4) pegar el lote entre un proyecto Windows y uno WSL | **OK parcial** (como FR-59 AC2) |
| | | Arrastre de la selección al Explorador (S182) | **OK** (Dev 78: 3 → 3 copias; Ctrl+A de 209 → 207 archivos; **1 y 5 y UNC WSL: manual pendiente**) |
| FR-64 cierre | 79 (este documento) | NFR-1/2/4/6/7/10 sin regresión | §1: **sin regresión** en todos; NFR-7 fuera de objetivo hoy en ambas variantes (E1) |
| | | idle de 5 min con 1 000 seleccionados: 0 wakeups | **OK** (§2.1) |
| | | Ctrl+A, Mayús+clic, limpiar < 50 ms con 5 000 / 50 000 filas | **OK** (§2.2; plan B no necesario) |
| | | borrar/mover 2 000 con la UI respondiendo | **OK tras el arreglo de `reduce_rels`** (§2.3; antes: parones de 850 ms) |
| | | manual y test de atajos | **OK** (§3) |

## 5. Deuda residual y backlog (recogido de `docs/qa/76…78.md` y de esta story)

**Resuelto aquí**
- **`reduce_rels` O(n²) en el hilo de UI** (850 ms con 2 000 elementos; ~5 s con 5 000): corregido, con test (§2.3). No estaba en ningún QA: lo destapó la medición con 2 000 elementos.

**Defectos/observaciones nuevos de la 79** (no se arreglan aquí; vuelven como story si el orquestador lo decide)
- **E1 (media, medición)**: NFR-7 = 2,23 s en v1.3 y en v1.4 (objetivo < 2 s), frente a 1,34 s en la 75 con el mismo binario base. Deriva del host/WSL de hoy (no de v1.4: −4 ms). Repetir con el host en reposo; si persiste, investigarlo como regresión de entorno (WSL, antivirus) y no de código. También NFR-1 +40 ms sobre la 75 en ambas variantes.
- **E2 (baja)**: NFR-4 absoluto sigue «Marginal» (197,0 MB frente a < 150; tolerancia ≤ 250), sin regresión (−0,1 MB). **B3** sigue: las cifras de release usan el helper instalado (antiguo: sin `keep_going` ni barra fluida).
- **E3 (baja)**: en una de dos pruebas de mover 2 000 en Windows hubo un parón de UI de 93 ms (y 975 ms en la primera ventana tras arrancar y crear los archivos), no reproducido en la repetición (10,8 ms máx.). Probable antivirus/caché de disco; sin atribuir.
- **E4 (media, sin medir)**: borrar 2 000 elementos por la **Papelera de Windows** (una llamada `SHFileOperation`/`IFileOperation` por lote) no se midió para no llenar la Papelera del usuario; solo WSL (definitivo) y mover en Windows. Medir en el checklist (§7) con carpeta de prueba.
- El paso `nop` del arnés no existe en el despachador de ganchos («paso desconocido nop»), inocuo.

**Pendientes de QA 76–78**
- **Ámbito con dos pestañas** (76; el «+» abre el selector nativo, no manejable con el arnés): solo por código.
- **`copied_flags` por nombre único con enlaces simbólicos padre WSL↔Windows** (77 riesgo 1): heurística; ante la duda no borra. Sin verificar con carpetas reales.
- **HDROP de 1 y 5 y proyectos WSL como UNC hacia el Explorador** (78; probados 3 y 209 en Windows). Arrastre OLE solo arranca al salir de la ventana (hallazgo de arnés, no de producto).
- Cortar entre proyectos con fallos: los fallidos pertenecen al árbol de origen y el árbol que ejecuta no los selecciona (78); el aviso sí los nombra.
- Resaltado de la carpeta destino de `drag_over` indistinguible si ya está seleccionada (78; `drop_admits` con test).
- `Selection::prune_hidden`: colapsar una carpeta foco con hijos seleccionados y sin ella seleccionada deja la selección vacía (válido, 76).
- **Papelera real** (Dev 78: los `agm-d78-*` enviados por la prueba quedan en la Papelera del usuario) y **DPI ≠ 100 %** (resaltado, fantasma «N elementos»).
- Heredados de v1.3 (`docs/v1-3-resultados.md` §5 y §7): D1 barra con salida continua, D2 reinstalar el helper, D3 RAM retenida por D3D11, D4 cabecera de imagen estrecha, OLE desde el Explorador sobre la franja, `claude` real con la barra.
- **Helper**: el del usuario debe **reinstalarse** para que un lote continúe tras un fallo (`keep_going`); con el antiguo cada lote con error se detiene («K de N completados; se detuvo») y cortar entre proyectos no borra ningún origen (seguro).

## 6. Limpieza

Borrados al terminar: `C:\Users\angel\dev\agm-d79` (copia de compilación con su `target\`), `C:\Users\angel\dev\agm-d79-files` (raíz de prueba de Windows), `%TEMP%\agm-d79-*` (ejecutables base/nuevo/hooks, estados, logs, scripts), `%TEMP%\agm-test-state06`/`agm-test-local06` de `throughput.ps1`, `/tmp/agm-d79*` (helper aislado, fuente de la base, árboles de prueba), `/tmp/agm100m.txt` (creado por `throughput.ps1` en esta sesión), mis servidores tmux (`agm-d79-*`, siempre con `-L`) y el `target/` del worktree. La instalación del usuario (`C:\Users\angel\AppData\Local\Programs\AGCIA`, su `agcia.exe` en marcha PID 38600, su `state.json`, su helper `~/.local/bin/agm-helper`, `~/.cache/agcia`, `~/.claude*`) y sus sesiones tmux **no se tocaron**; nada se envió a la Papelera ni al portapapeles del usuario.

## 7. Checklist manual para el usuario

Orden sugerido tras reinstalar el helper (`bash scripts/install-helper.sh` en WSL: necesario para que un lote continúe tras un fallo) y actualizar `agcia.exe`.
1. **Gestos con ratón real**: `Ctrl+clic` y `Mayús+clic` (y `Ctrl+Mayús+clic`) en un árbol de Windows y en uno de WSL: resaltado, ancla y foco; ni abrir archivos ni expandir carpetas; el doble clic con `Ctrl` se ignora.
2. **Foco**: `Ctrl+A` y `Esc` con el foco en el **árbol** (selecciona/limpia), en la **terminal** y en el **editor** (siguen siendo de ellos; la selección del árbol se atenúa y no cambia).
3. **Ámbito con dos pestañas**: selecciona 3 elementos en la pestaña A, cambia a la B (selección propia, sin cruzar), vuelve a la A (se conserva). Un lote nunca mezcla proyectos.
4. **Arrastre de lote**: arrastrar una fila seleccionada lleva toda la selección («N elementos» en la fantasma); una no seleccionada lleva solo esa; soltar sin mover (carpeta que ya los contiene, o sobre un elemento del lote) no hace nada; soltar fuera del árbol no hace nada; con `Ctrl` copia.
5. **Mover, copiar, cortar y borrar en lote** en Windows, en WSL y **entre proyectos** (Windows↔WSL): cortar 5 elementos y pegar en el otro proyecto copia y borra el origen solo si se copió bien; probar con **enlaces simbólicos** dentro del lote y en carpetas padre simbólicas (`copied_flags`, riesgo 1 de la 77: ante la duda no debe borrar el origen).
6. **Papelera real**: eliminar 4 archivos de prueba de Windows (nombres `agm-…`): un solo diálogo, todos van a la Papelera de una vez y se pueden restaurar; luego una carpeta de prueba con ~2 000 archivos (la UI debe seguir respondiendo y la Papelera no debe bloquearse) y vaciar lo propio.
7. **Menú contextual de lote**: clic derecho sobre una fila de la selección (la conserva; Copiar/Cortar/Pegar/«Eliminar N elementos» activos; Renombrar, Nuevo archivo y Nueva carpeta deshabilitados); sobre una fila fuera de la selección (queda solo esa); `F2` con varios no hace nada.
8. **Arrastrar a una terminal WSL y al Explorador** con **1, 5 y 200** elementos: una línea de rutas sin Intro (tope de 256 con aviso «256 de N»); en el Explorador copias idénticas, también con un proyecto WSL (`\\wsl.localhost\…`) y Ctrl+A de una carpeta grande.
9. **Cambios externos y colapso**: borrar desde fuera 2 de 5 seleccionados (quedan 3, sin error); colapsar una carpeta con hijos seleccionados (se deseleccionan y `Supr` no los toca).
10. **Errores parciales y cancelar**: mover varios archivos con uno abierto/bloqueado por otro programa (aviso único «K de N completados; fallaron: …», el fallido queda seleccionado); **cancelar a mitad** un lote grande con el botón «Cancelar» del pie del árbol («Cancelado: K de N»; árbol consistente).
11. **`copied_flags`/helper antiguo**: con el helper **antiguo** aún instalado, un lote con fallo debe decir «K de N completados; se detuvo: …» y no borrar ningún origen al cortar; tras reinstalar el helper, el resto del lote debe completarse.
12. **DPI distinto de 100 %** (125–200 % y mixto): resaltado de selección, barra de foco, fantasma «N elementos».
13. **Sin regresiones**: clic simple (vista previa) y doble clic, `F2`, `Ctrl+N`, `Supr` con un solo elemento, pegar una captura, divisores y barras de v1.3.
14. Heredado de v1.3 (`docs/v1-3-resultados.md` §7) que siga pendiente.
