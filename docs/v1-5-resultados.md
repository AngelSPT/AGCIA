# Resultados de cierre de v1.5 (story 83)

2026-11-28, máquina de destino (S1). **Base = v1.4** (master `2a8689b`, la v1.4 instalada; release compilado desde ese commit con `git archive`, **no** el ejecutable instalado) frente a **v1.5** (HEAD de la rama de la 83, que incluye 80–82), builds **release sin ganchos de test**, compilados en secuencia en una única copia de Windows (`C:\Users\angel\dev\agm-d83`, borrada al final) y ejecutados desde `%TEMP%\agm-d83-{base,new}`, **alternados** (base/nuevo/base/nuevo…). Estado, `LOCALAPPDATA` y sockets tmux propios (`agm-d83-*`); `claude` real en los escenarios de 6 y 10 paneles. Capturas con `PrintWindow`. **Ninguna medición inyecta teclas ni ratón salvo una**: el barrido de ratón con Ctrl de §2.3 (movimiento real con guarda estricta de primer plano y de ventana bajo el puntero por PID/HWND antes de cada movimiento; ni un clic ni una tecla salvo Ctrl; el navegador no se abrió: sin clics no hay aperturas, y `AGM_TEST_URL_LOG` no hizo falta).

**Condición del host.** El usuario trabajaba (Teams, Edge, un `next-server` en WSL al 160 % de un núcleo al empezar); cargas de CPU de Windows registradas antes de cada ronda en los logs (3–35 %; WSL `loadavg` 0,1–5,7). Frío real no medido (sin reinicio). La app de prueba toma el primer plano al arrancar, como en la 66/75/79.

Scripts: `bench/s83-run.ps1` (NFR-1/2/4/6/7, `noconsole` y `cat`; usa `s83-cierre.ps1`, `s83-idle.ps1`, `s83-throughput.ps1`, copias de los de la 79 con sockets `agm-d83-*`), `bench/s83-nfr7.ps1` (NFR-7 con el host en reposo), `bench/s83-latswap.ps1` (NFR-2 con orden invertido), `bench/s83-idle0.ps1` (reposo sin terminales), `bench/s83-hover.ps1` (barrido de ratón con Ctrl), `bench/s83-conf.sh` (coste del `if-shell` de `agm.conf`) y el parche temporal `bench/s83-linkbench.patch` (contadores internos). JSON, capturas y logs en `bench/results/v1-5/` (`logs/*.log`).

> **Helper usado.** Como en la 75/79, los release sin `test-hooks` **ignoran `AGM_HELPER_BIN`**: base y nuevo usaron el **helper instalado del usuario** (anterior a v1.5: sin `stat` ni `Cwd`; con él la v1.5 degrada a `READ_FILE` ≤ 4 candidatos y sin cwd). Lo que depende del helper nuevo (hover con Ctrl con `STAT`) se midió con un **release `--features test-hooks`** (`%TEMP%\agm-d83-hooks`) **con el parche temporal** `bench/s83-linkbench.patch` (contadores atómicos en `LinkResolver` y cronómetro alrededor de `cands_at`, volcados a `AGM_LINK_BENCH`; **no está en el código fuente de la rama**) y el helper release de esta rama (`AGM_HELPER_BIN=/tmp/agm-d83/agm-helper`).

## 1. NFR antes (v1.4) / después (v1.5)

| NFR | Objetivo | v1.4 (base, hoy) | v1.5 (hoy) | Veredicto | JSON |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles `claude`, 10 templados × 3 rondas alternadas («ventana visible que responde») | < 300 ms p50 | p50 por ronda 284,8 / 312,9 / 281,7 → media **293,1** | 323,0 / 265,3 / 256,5 → media **281,6** | **Pasa** (−11,5 ms; ambas cerca del límite). «ready» 398,2 → 382,9 y primer fotograma 374,9 → 358,1: sin regresión. Ambas ~45 ms por encima de la 79 (248/242): deriva del host de hoy (usuario trabajando), igual en base y nuevo; la ronda 1 de «nuevo» (323) coincide con carga de CPU del 35 % | `agm-none-startup-s83-{base,new}-r{1..3}-mvp10` |
| NFR-2 latencia (`--bench latency`, n=200 × 5 rondas × **3 series**; «total» p50) | < 10 ms | 1,574 / 1,570 (orden invertido) / 1,610 → **1,585** (mediana de 15 rondas 1,542) | 2,153 / 1,619 / 1,698 → **1,824** (mediana 1,738) | **Pasa** (1,8 ms frente a 10), **con una diferencia a vigilar**: +0,24 ms (+15 %) de media sobre las 3 series, pero la serie 1 (host al 22 %, primera hora, v1.5 siempre segundo) fue ruidosa solo en «nuevo» (2,27 / 2,07 / 2,95); sin ella +0,07 ms (+4 %); con el orden invertido (v1.5 primero) +0,05 ms. Parte app: 1,056 → 1,216 (mediana 1,023 → 1,173). Ver D1 de §5 | `agm-none-latency-s83{,b,sw}-{base,new}-r{1..5}` (las rondas 1–3 de la serie 1 se sobrescribieron por error al reutilizar la etiqueta; `logs/latency.log` conserva solo el «app» p50/p95; los «total» de las rondas 1–3 de la serie 1 —la base 1,574 de media y 2,27 / 2,07 de «nuevo»— solo constan aquí, y la 3.ª de «nuevo» (2,949) sí está en su JSON) |
| NFR-6 CPU reposo, 6 `claude`, 5 min, n=3 alternado | < 1 % de núcleo | media 0,021 / 0,026 / 0,026 %, p95 0,147 / 0,148 / 0,148 (`wakeups=0`, renders constantes) | 0,042 / 0,031 / 0,010 %, p95 0,148 / 0,147 / 0,096 (`wakeups=0`) | **Pasa**. 0 wakeups en las 6 corridas; renders constantes en cada corrida (30–35) | `agm-none-idle-s83-{base,new}-r{1..3}-claude6-run1` |
| NFR-4 RAM 10 paneles `claude` (Private WS, 60 s) × 3 | < 150 MB | 196,8 / 197,0 / 197,2 → **197,0 MB** | 197,1 / 197,2 / 197,1 → **197,1 MB** | **Marginal (absoluto)**, igual que v1.3/v1.4 (197,1) | `agm-none-ram-10-s83-{base,new}-r{1..3}-mvp10` |
| NFR-10 RAM frente a v1.4, mismos paneles | no subir > 10 MB | — | **+0,1 MB** | **Pasa** | ídem |
| NFR-7 restauración de 10 paneles (5 reaperturas + `kill-server`), **ronda del cierre con el usuario trabajando** (× 3) | < 2 s | p50 3029 / 2516 / 2404 → media **2650 ms** | 2878 / 2465 / 2449 → media **2597 ms** | **Sin regresión (−53 ms), pero NO cumple < 2 s hoy** (host cargado) | `agm-none-restore-s83-{base,new}-r{1..3}` |
| NFR-7 repetido **con el host en reposo** (× 4, `s83-nfr7.ps1`; Windows 7–22 % —incluye los 10 `claude` propios—, WSL `loadavg` 0,1 → 2,9 durante la propia corrida, usuario sin tocar nada 5 min antes) | < 2 s | p50 2448 / 2319 / 2446 / 2376 → media **2397 ms** (p95 2631–3214; recuperación tras `kill-server` 2326 ms) | 2261 / 2412 / 2281 / 2318 → media **2318 ms** (p95 2507–3092; recuperación 2328 ms; 10/10 `claude`, mismos PID) | **Sin regresión (−79 ms), pero NO cumple < 2 s: «Marginal»** (≤ 3 s). Con el host en reposo el resultado baja de 2,65 s a 2,40 / 2,32 s, **no** a los 1,34 s de la 75: queda ~0,4 s por encima del objetivo en las dos variantes (v1.4 y v1.5 miden lo mismo → no es de v1.5). Causa probable: arranque de los 10 `claude` + WSL de hoy (misma sesión de WSL ya «templada» por las rondas anteriores); no atribuible a código. Ver E1 de §5 | `agm-none-restore-s83r-{base,new}-r{1..4}` |
| NFR-5 salida masiva con tmux (`cat` 100 MB y `seq`, n=3 × 3 rondas alternadas, release sin ganchos) **sin Ctrl** | ≥ 60 fps y p99 de frame < 16,7 ms | cat: 147,1 / 139,7 / 147,8 fps (p99 de frame p50 13,0 / 14,9 / 13,3 ms; 7,1–7,4 MB/s); seq: 29,9* / 141,7 / 148,4 fps (p99 41,0* / 15,1 / 13,8 ms) | cat: 145,0 / 148,0 / 146,9 fps (p99 14,3 / 12,8 / 13,2 ms; 6,5–7,6 MB/s); seq: 141,8 / 147,0 / 146,4 fps (p99 15,5 / 14,2 / 14,0 ms) | **Pasa y sin cambio** (cat: 144,9 → 146,6 fps; seq sin la ronda anómala 145,1 → 145,1). *La ronda 1 de seq de la **base** (29,9 fps, p99 41 ms) es una muestra aislada del host (ventana sin foco: GPUI baja a 30 fps), no repetida; es del lado v1.4 | `agm-none-throughput-{cat,seq}-tmux-s83-{base,new}-r{1..3}` |
| FR-32 sin consolas (`noconsole.ps1`, 30 s) | 0 ventanas | — | cold **0**, killhelper **0**, 0 ajenas | **Pasa** | `noconsole-s83-{cold,killhelper}` |

## 2. Mediciones propias de v1.5 (FR-70)

### 2.1 Reposo con y sin terminales (AC1)
`AGM_STATS=1` registra renders y wakeups cada 10 s. **Con 6 terminales** (`claude`, 5 min × 3 por variante): ver NFR-6 en §1: **`wakeups=0`** en las 6 corridas, v1.4 y v1.5 idénticos, CPU media ≤ 0,04 %. **Sin terminales** (estado vacío, 3 min, `s83-idle0.ps1`): CPU p95 0,145 % (v1.4) / 0,147 % (v1.5); `renders=13 wakeups=9` **constantes de principio a fin en las dos** (los 9 son del arranque: 0 en reposo). **Pasa**: la v1.5 no añade temporizadores ni despertares (el hover y la detección cuelgan solo de eventos de entrada con Ctrl; `paint` no hace nada sin tramos). JSON: `agm-none-idle-s83-{base,new}-r1-sinterm`.

### 2.2 Coste de la detección (AC3) — `term_links::tests::s83_coste_de_deteccion_en_500_columnas_y_4_filas_unidas` (`#[ignore]`)
Micro-benchmark puro (sin FS): `logical_line` + `detect` + `spans_of` con el puntero en cada una de las 500 columnas, ×20; rejilla de acceso O(1) como la de alacritty. Release en WSL con el host ocupado:

| Caso | Caracteres | Media | p99 | Máx. (planificador del host) |
|---|---|---|---|---|
| 1 fila × 500 columnas | 500 | **9,0 µs** | 32,1 µs | 1 729 µs (un pico aislado) |
| 4 filas unidas × 500 columnas (2 variantes: unida y solo la fila) | 2 000 | **27,5 µs** | 87,4 µs | 841 µs |

**Pasa** (AC3: < 1 ms; es ~35× menor de media, ~11× en p99): el máximo solo supera 1 ms en picos de planificación del propio proceso de prueba (mismo orden en las dos). El test exige media y p99 < 1 ms en release. En la aplicación real (§2.3) la detección completa por celda nueva (`cands_at` con bloqueo de la rejilla, en el ancho real de ~1 080 px ≈ 130 columnas) midió **media 19 µs, máx. 182 µs, 0 de 1 760 por encima de 1 ms**.

### 2.3 Hover con Ctrl moviéndose continuamente (AC1/AC3/AC4) — `bench/s83-hover.ps1`
Release `test-hooks` + parche temporal + helper nuevo; 1 pestaña, 1 terminal bash con 36 líneas de rutas (existentes y no, relativas, absolutas, con sufijo y URLs); ventana 1200×800 px, barrido en zigzag a ~64 movimientos/s sobre la terminal durante 30 s por fase (≈1 920 movimientos). Fases: reposo, barrido **sin** Ctrl (el ratón va a tmux: `mouse on`) y barrido **con** Ctrl (hover). Dos repeticiones (`s83-hover-new`, `-new2`).

| Fase | CPU del árbol (% de un núcleo) rep. 1 / 2 | renders / wakeups |
|---|---|---|
| reposo (30 s) | 0,05 / 0,00 | 0 / 0 |
| barrido sin Ctrl | 1,09 / 1,35 | 27 / 24 y 26 / 23 (los informes de ratón a tmux) |
| barrido **con** Ctrl continuo | **1,72 / 0,99** | 68 / 0 y 70 / 0 |

Con Ctrl el coste es del orden del barrido normal (la rep. 1 sube 0,6 puntos; la rep. 2 baja 0,4: dentro del ruido) y **no hay wakeups** (los renders son del subrayado al cambiar de enlace, no por movimiento). Contadores internos (idénticos en las dos repeticiones): **detección** n = 1 760, media 19,0 / 18,8 µs, máx. 182 / 127 µs, **0 por encima de 1 ms**; **resolvedor**: 45–46 peticiones (`submit`), 45 trabajos de fondo lanzados, **máximo de trabajos en vuelo por panel = 1**, 41 lotes `STAT` y **máximo de comprobaciones `stat` concurrentes = 1** (AC4: ≤ 1 en vuelo + 1 en cola; la cola es una sola plaza por construcción y no se superó). **Pasa**. Capturas: `bench/results/v1-5/s83-hover-new.png`, `-new2.png`.

### 2.4 Salida continua sin Ctrl (AC2)
Ver NFR-5 de §1: `cat` de 100 MB y `seq` con tmux, v1.4 frente a v1.5 alternados: **sin cambio dentro del ruido** (146,6 frente a 144,9 fps; p99 de frame 13,4 frente a 13,7 ms). No hay trabajo en la ruta de la salida de la PTY: el hover solo se calcula en eventos de ratón con Ctrl y la rejilla nunca se escanea por frame (revisión de código; no hay contador de detecciones durante `cat`).

### 2.5 Coste del `if-shell` de `tmux/agm.conf` (OSC 8, story 82) — `bench/s83-conf.sh`
Arranque de un servidor tmux 3.4 **nuevo** (`new-session -d` con `-f`, socket `agm-d83-c`), 40 repeticiones alternadas: con el bloque **14,64 ms** de media (p95 15,5) frente a sin él **10,25 ms** (p95 11,0): **+4,4 ms**, una sola vez por servidor nuevo (fork de `sh`/`tmux`/`sed`/`sort`; síncrono a propósito, QA 82). Con tmux 3.4 el cliente queda con `*:hyperlinks` en `terminal-features`. Despreciable frente a NFR-1 (el servidor tmux es de WSL, no del arranque de la ventana).

## 3. `scripts/check.sh` y calidad
- `bash scripts/check.sh` (`AGM_WIN_DST=/mnt/c/Users/angel/dev/agm-d83`) con **todos los cambios de la 83**: **EXIT 0** (build Windows del workspace, build WSL de helper/proto, tests WSL de helper/proto/tree y `agm-core --lib -- --include-ignored` —521 tests, 0 fallos—, `dead_pane`, `qa24_respawn`, `panel_driver`, contraste y `no_literals` de `agm-theme` (NFR-8/9; sin tokens nuevos), `agm-theme` sin dependencias, `agm-core` sin gpui, `cargo deny`: advisories/bans/licenses/sources ok). Log: `bench/results/v1-5/logs/check.log`.
- `cargo test -p agm-ui --lib` (WSL): **103 passed, 1 ignored** (el micro-benchmark), incluida la sincronía registro↔manual y la comprobación nueva `el_manual_documenta_los_enlaces_de_ruta_de_v1_5`.
- **Clippy** (`cargo clippy -p agm-core -p agm-ui --lib --tests --features agm-ui/test-hooks`, WSL): **0 avisos nuevos**; `term_links.rs` y `manual_view.rs` sin avisos (el único de la rama en lo tocado, `&j` innecesario del test nuevo, se corrigió); los restantes son los preexistentes de `tabs.rs`, `term_view.rs`, `tree.rs`, `term.rs`, `viewer.rs`, etc. Log: `logs/clippy.log`.
- **Manual y registro de atajos**: `docs/manual-usuario.md` pasa a «versión 1.5» con la sección **«Enlaces de ruta en la terminal (`Ctrl+clic`)»** (formatos y sufijos reconocidos, solo se enlaza lo que existe y cómo se resuelven las relativas, destinos —archivo/imagen/carpeta/fuera de proyecto/URL—, OSC 8 y requisito de tmux ≥ 3.4 con servidor nuevo, rutas partidas, historial y modo copia, que el clic no llega al programa) y los límites (espacios solo entre comillas, cursor de mano hasta mover el ratón, sin foco, helper antiguo/modo `wsl.exe` sin `~`, sin tmux, otra distro) y dos entradas de «Solución de problemas». `agm-core::shortcuts` ya tenía `Ctrl+clic` (Terminal) desde la 82: **0 atajos faltantes**; la fila de la guía apunta a la sección; los tests de sincronía pasan.

## 4. FR-65…70: estado de cada AC
Leyenda: **OK** = verificado con evidencia en el informe QA/Dev indicado; **manual pendiente** = no verificable sin el usuario (checklist §7).

| FR | Story / evidencia | AC | Estado |
|---|---|---|---|
| FR-65 detección | 80 (`docs/qa/80.md`), 81 (`docs/qa/81.md`), 82 (`docs/qa/82.md`) | (1) cada formato resuelve a ruta y línea/col (tests puros de `detect`) | **OK** (`termlink`, `formatos_reales_qa`) |
| | | (2) ruta inexistente o `a/b` que no es archivo → sin subrayado ni acción | **OK** (QA 82 en real: `src/nope.rs`, `and/or`, `example.com`) |
| | | (3) relativa en cwd y en raíz → gana el cwd | **OK** (tests 81; QA 82: `rel.txt` tras `cd sub` + Intro) |
| | | (4) `src/a.rs:12:5.` abre en 12:5 | **OK** (QA 82 en real) |
| | | (5) espacios solo entrecomillados | **OK** (tests 80). **Con `claude` real: manual pendiente** |
| | | (6) la validación no bloquea el pintado (helper lento) | **OK** (tests 81 `helper_lento_no_bloquea_al_llamante`; esta story: no se midió un ping de UI durante el hover; sí 0 wakeups y detección ≤ 182 µs con el barrido continuo) |
| FR-66 gesto | 82 | (1) 0 informes de ratón con Ctrl y `mouse on` | **OK** (QA 82: programa con ratón SGR 1000/1002/1003/1006 → 0 informes con Ctrl). **Con Claude Code real: manual pendiente** |
| | | (2) clic simple selecciona/copia como antes | **OK** (QA 82: `<0;33;9M`+`m` íntegros) |
| | | (3) Ctrl+hover subraya y mano; soltar Ctrl lo quita sin mover | **OK parcial**: el subrayado se retira al instante; **el cursor de mano persiste hasta mover el ratón** (límite de GPUI/Windows, defecto menor D2) |
| | | (4) Ctrl+rueda y Ctrl+tecla sin cambios | **OK por código** (`link_gate` solo toca el botón izquierdo y el movimiento); **manual pendiente** |
| | | (5) con el menú contextual abierto, Ctrl+clic fuera lo cierra | **manual pendiente** (por código cierra el menú y no abre nada) |
| FR-67 destino | 80, 82 | (1) `a.rs:42:7` abre con el cursor en 42:7 | **OK** (QA 82: 12:5) |
| | | (2) PNG → visor de imágenes | **manual pendiente** (flujo existente `make_viewer`; QA 80 por código) |
| | | (3) carpeta → revelada en el árbol | **manual pendiente** (por código; QA 80) |
| | | (4) archivo abierto con cambios sin guardar → se conserva el búfer | **OK** (QA 80: `goto` con el editor activo no toca el búfer) |
| | | (5) `C:\…` en terminal WSL = `/mnt/c/…` | **OK** (tests `target_for`/`to_wsl`). **manual pendiente en real** |
| | | (6) archivo borrado entre hover y clic → aviso sin pánico | **OK por código** (`LoadFailed` → «No se puede abrir…»); **manual pendiente** |
| FR-68 partidas | 82 | (1) ruta de 120 car. en 80 columnas → un enlace | **OK** (QA 82: ~140 car. con ambos tramos subrayados) |
| | | (2) dos rutas en filas contiguas no se fusionan | **OK** (QA 82 en real) |
| | | (3) tras subir con la rueda, igual | **OK** (Dev 82; no repetido en QA ni aquí) |
| | | (4) Ctrl+clic en modo copia no lo cierra ni cambia la selección | **OK** (Dev 82; no repetido en QA). **manual pendiente** con selección real |
| FR-69 URLs/OSC 8 | 80, 82 | (1) `https://example.com/a?b=1)` abre sin el `)` | **OK** (QA 82: `open_url("https://example.com/a?b=1")` interceptada; el navegador no se abrió) |
| | | (2) `file:` y `javascript:` no abren | **OK** (QA 80 `shellopen`; QA 82 OSC 8 `javascript:`) |
| | | (3) URL partida por wrap se une | **OK por tests** (`logical_line`); **manual pendiente** en real |
| | | (4) sin OSC 8 en tmux, el resto funciona | **OK** (QA 82; tmux < 3.4 **manual pendiente**) |
| FR-70 cierre | 83 (este documento) | NFR-1/2/4/6/7/10 sin regresión | §1: **sin regresión** salvo la diferencia de NFR-2 a vigilar (D1: +0,07…0,24 ms sobre 1,6 ms, ≪ 10 ms); NFR-7 fuera de objetivo hoy en ambas variantes (E1) |
| | | (1) idle con y sin terminales → 0 wakeups extra | **OK** (§2.1) |
| | | (2) `cat` grande sin Ctrl idéntico a v1.4 | **OK** (§2.4) |
| | | (3) Ctrl+mover en 500 columnas < 1 ms (sin FS) | **OK** (§2.2: media 9 / 27,5 µs; §2.3 en real: media 19 µs) |
| | | (4) ≤ 1 comprobación de existencia en vuelo por panel | **OK** (§2.3: máximo 1 trabajo y 1 `stat` concurrente) |
| | | (5) checklist manual en `docs/v1-5-resultados.md` | **OK** (§7) |

## 5. Deuda residual y backlog (recogido de `docs/qa/80…82.md` y de esta story)

**Defectos/observaciones nuevos de la 83** (no se arreglan aquí; vuelven como story si el orquestador lo decide)
- **D1 (baja, medición)**: NFR-2 total 1,585 → 1,824 ms de media de 15 rondas (+15 %; +4 % sin la serie ruidosa), parte app +0,16 ms. Muy por debajo de 10 ms y con el orden invertido casi sin diferencia; no se encontró una causa (el hover solo trabaja con Ctrl; `on_key` solo invalida el cwd en Intro). Repetir con el host en reposo absoluto y, si persiste, bisecar entre 2a8689b y HEAD (80/81/82).
- **D2 (baja, 82)**: el cursor de mano persiste tras soltar Ctrl sin mover el ratón (`WM_SETCURSOR` solo con movimiento; no se parchea el vendor). Documentado en el manual.
- **D3 (baja)**: cuando el parche temporal `s83-linkbench.patch` no está, no hay contadores de en vuelo en el binario; el invariante (1 trabajo + 1 en cola) está cubierto por tests de la 81 y por la medición de §2.3. Si se quisiera vigilar de forma permanente habría que añadir un contador bajo `test-hooks`.
- **E1 (media, medición)**: NFR-7 = 2,40 s (v1.4) y 2,32 s (v1.5) con el host en reposo (objetivo < 2 s; 1,34 s en la 75; 2,23 s en la 79): **Marginal** en las dos variantes, igual de la 79; sin regresión (−79 ms). La hipótesis de «solo carga del host» de la 79 queda **descartada como única causa**: con el host en reposo sigue ~0,4 s por encima de la 75. Investigar como regresión de entorno (WSL/Windows, versión de `claude`, antivirus) y no de código.
- **E2 (baja)**: NFR-4 absoluto «Marginal» (197,1 MB frente a < 150; tolerancia ≤ 250), sin regresión (+0,1 MB). **B3** sigue: las cifras de release usan el helper instalado (antiguo: sin `stat`/`Cwd`/`keep_going`).
- **E3 (baja)**: una muestra aislada de `seq` de la base con 30 fps en la ronda 1 (ventana sin foco); no repetida.
- **E4**: `cargo clippy --all-targets` en Linux falla en el ejemplo `remote` de `agm-core` (preexistente).

**Pendientes de QA 80–82**
- `claude` real con Ctrl+clic (formato real de `Read(…)`/`Update(…)`, TUI con ratón; 82), helper lento en real (`pending_open`; solo tests de la 81), modo copia/scrollback repetido en real (Dev 82), carpeta y PNG en real (80), tmux < 3.4 (sin OSC 8).
- Helper del usuario **antiguo** (no se reinstala por regla): sin `stat` ni `Cwd` hasta `bash scripts/install-helper.sh`; `~` sin resolver en modo `wsl.exe` (documentado en el manual).
- OSC 8: el destino puede diferir del texto visible (propio del estándar; abre solo tras un Ctrl+clic explícito; 82). `announce_fail` activo mientras viva el visor (80, inofensivo). `pending_goto` sin consumir si la carga falla (80, sin efecto).
- Heredado de v1.3/v1.4 (`docs/v1-3-resultados.md` §5/§7, `docs/v1-4-resultados.md` §5/§7): D1 barra con salida continua, D2 reinstalar el helper, D3 RAM por D3D11, D4 cabecera de imagen estrecha, E3/E4 de la 79 (Papelera de 2 000), ámbito con dos pestañas, DPI ≠ 100 %.

## 6. Limpieza
Borrados al terminar: `C:\Users\angel\dev\agm-d83` (copia de compilación con su `target\`), `%TEMP%\agm-d83-*` (ejecutables base/nuevo/hooks, estados, logs, scripts) y `%TEMP%\agm-d83-tp*`, `/tmp/agm-d83*` (helper aislado, fuente de la base, scripts), `/tmp/agm100m.txt` (lo creó `throughput.ps1` en esta sesión), mis servidores tmux (`agm-d83-*`, siempre con `-L`) y el `target/` del worktree. La instalación del usuario (`AppData\Local\Programs\AGCIA`, su `agcia.exe` en marcha, su `state.json`, su helper `~/.local/bin/agm-helper`, `~/.cache/agcia`, `~/.claude*`) y sus sesiones tmux **no se tocaron**; no se abrió el navegador ni se usó el portapapeles.

## 7. Checklist manual para el usuario (Windows real; FR-70 AC5)
Orden sugerido tras reinstalar el helper (`bash scripts/install-helper.sh` en WSL: necesario para `stat` y el cwd del panel) y actualizar `agcia.exe`. Para la 3.ª y la 9.ª, **reinicia el servidor tmux de `-L agm`** (solo el de AGCIA; no tus sesiones propias) para que cargue `agm.conf` con `hyperlinks`.
1. **Ctrl+clic con `claude` real y tmux `mouse on` (R48)**: en un panel con Claude Code, mantén `Ctrl` sobre `Read(src/…)`/`Update(…)`/`⎿ ruta:12`: subrayado y mano; el clic abre el archivo en esa línea; **Claude Code no recibe ningún clic** (el TUI no reacciona ni cambia el foco del prompt). Probar también un TUI con ratón (vim `:set mouse=a`, `htop`): sin modo de ratón colgado tras `Ctrl+clic`, `Ctrl+arrastre` y soltar `Ctrl` entre el down y el up.
2. **Rutas partidas y cajas de TUI (R49)**: una ruta larga o una **URL `https://…` larga** que Claude Code o el wrap parten entre filas (FR-69 AC3): un solo enlace con ambos tramos subrayados; dos rutas en filas contiguas no se fusionan; en una caja de TUI (bordes `│`) solo enlaza lo que existe.
3. **OSC 8 en tmux ≥ 3.4 (R54)**: con servidor nuevo, `printf '\e]8;;https://example.org\e\\enlace\e]8;;\e\\\n'`: `Ctrl+clic` abre `https://example.org` (el destino, no el texto); con un servidor antiguo o tmux < 3.4, solo las URL/rutas visibles.
4. **Subrayado sin foco (R55)**: con la ventana sin foco, `Ctrl` + mover: el subrayado aparece al primer movimiento; el clic siempre recalcula.
5. **Destinos**: abrir (a) un archivo del proyecto con `:línea:col`, (b) una imagen (visor de imágenes), (c) una carpeta (se revela en el árbol sin cambiar el visor), (d) una URL `https://…` (navegador predeterminado, sin el paréntesis final), (e) un archivo **fuera del proyecto** (visor con el nombre completo, árbol intacto), (f) uno **borrado** entre el hover y el clic (aviso «No se puede abrir …», sin cierre), (g) un archivo ya abierto con cambios sin guardar (se conserva el búfer), todo en un proyecto **WSL** y en uno **Windows** (`C:\…` en una terminal WSL abre lo mismo que `/mnt/c/…`).
6. **Ctrl+clic fuera de enlace y menú contextual**: sobre texto que no es enlace no hace nada ni llega al programa; con el menú contextual abierto, `Ctrl+clic` fuera lo cierra sin abrir nada; `Mayús+clic` y clic derecho como siempre; `Ctrl+Mayús+clic` no abre.
7. **Modo copia y scrollback**: subir con la rueda/`Shift+RePág` y abrir una ruta visible; en modo copia de tmux con selección activa, `Ctrl+clic` abre sin salir del modo ni cambiar la selección.
8. **Helper lento y helper antiguo**: con el helper **antiguo** instalado, el gesto funciona (más lento, sin `~` y sin cwd del panel: solo carpeta del proyecto); tras reinstalar, `~/…` y las relativas del cwd (`cd sub` + Intro) funcionan. Con `/mnt/c` o una ruta lenta, el subrayado tarda pero la ventana nunca se bloquea.
9. **tmux < 3.4** (si tienes uno): ninguna advertencia al arrancar el servidor de AGCIA y todo menos OSC 8 funciona.
10. **Cursor de mano**: tras soltar `Ctrl` sin mover el ratón, el subrayado desaparece pero el cursor de mano queda hasta el siguiente movimiento (conocido, D2).
11. **DPI distinto de 100 %** (125–200 % y mixto): posición del subrayado y del clic sobre rutas, también con wrap y caracteres anchos.
12. **Sin regresiones**: clic simple, doble/triple clic, selección con arrastre y `Mayús`, rueda, clic derecho, `Ctrl+rueda`, pegado, barra de desplazamiento y rendimiento percibido con `cat` de un archivo grande.
13. Heredado de v1.3/v1.4 que siga pendiente (`docs/v1-3-resultados.md` §7, `docs/v1-4-resultados.md` §7).
