# Resultados de cierre de v1.2 (story 66)

2026-11-24, máquina de destino (S1). **Base = v1.1** (`cacc1c8`, release; el binario instalado del usuario) frente a **v1.2** (master `38e0990` + deudas triviales de la 66), builds **release sin ganchos de test**, cada uno compilado en su propia copia de Windows (`agm-s66-base`, `agm-s66`, ambas borradas al final) y ejecutado desde `%TEMP%\agm-s66-{base,new}`, binarios **alternados** (base/nuevo/base/nuevo…). Estado, sockets tmux (`s66m`, `s66i`, `s66nc`, `s66t`), `LOCALAPPDATA` y caché propios; `claude` real en los escenarios de 6 y 10 paneles. Host: escritorio desbloqueado con el usuario trabajando (carga de CPU del host 0–23 %, anotada en los logs); sin `wsl --shutdown` (hay sesiones del usuario: frío real no medido). Scripts: `bench/s66-run{1..8}.ps1` (orquestación), `bench/s66-cierre.ps1` y `bench/s66-idle.ps1` (copias de `cierre37.ps1`/`idle24.ps1` con sockets y carpetas propios), `bench/s66-in.ps1` (entrada real; **no roba el primer plano**: aborta si la ventana no es la propia), `bench/gate38.ps1` (latencia), `bench/noconsole.ps1` (ahora con `-Root`/`-SockName`). JSON y logs en `bench/results/v1-2/`.

> **Helper usado.** Los binarios release sin `test-hooks` **ignoran `AGM_HELPER_BIN`** (por diseño, D4 de QA 34): en todas las mediciones NFR-1/2/4/6/7 y `noconsole`, base y nuevo usaron el **helper instalado del usuario** (0.1.0, sin `usage`), el mismo para ambos. Para el panel de uso (que exige el helper nuevo) se usó un release con `--features test-hooks` y el helper release de esta rama, aislado (`XDG_CACHE_HOME=/tmp/agm-s66-cache`); no se tocó el helper ni la caché del usuario.

## 1. NFR antes (v1.1) / después (v1.2)

| NFR | Objetivo | v1.1 (base, hoy) | v1.2 (hoy) | Veredicto | JSON |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles `claude`, 10 templados × 4 rondas alternadas. Métrica del harness: ventana visible que responde | < 300 ms p50 | p50 por ronda 175,7 / 178,8 / 174,8 / 169,2 → media **174,6** | 212,5 / 226,9 / 208,9 / 190,1 → media **209,6** | **Pasa en absoluto; empeora +35 ms (+20 %) en «ventana visible»**, > 10 %: ver §1.1 (primer fotograma interno y «ready» **idénticos**) | `agm-none-startup-s66-{base,new}-r{1..4}-mvp10` |
| NFR-2 latencia app (`--bench latency`, n=200 × 5) | < 10 ms | p50 0,849 / 1,051 / 0,828 / 1,169 / 0,947 → **0,969** | 1,128 / 0,917 / 0,961 / 0,972 / 0,944 → **0,984** | **Pasa** (Δ +0,015 ms, ruido; el p95 de base tuvo un 37 ms en r4) | `agm-none-latency-s66-{base,new}-r{1..5}` |
| NFR-6 CPU reposo, 6 `claude`, 5 min, n=3 alternado | < 1 % de núcleo | media **0,026 / 0,016 / 0,016 %**, p95 0,149 (`wakeups=0`) | **0,026 / 0,047 / 0,073 %**, p95 0,149 / 0,150 / 0,437 (`wakeups=0`) | **Pasa** (muy por debajo de 1 %; tendencia ligeramente al alza, ver §1.1) | `agm-none-idle-s66-{base,new}-r{1..3}-claude6-run1` |
| NFR-4 RAM 10 paneles `claude` (Private WS, 60 s, 56 procesos) × 4 | < 150 MB | 196,1 / 195,7 / 195,4 / 195,9 → **195,8 MB** | 196,8 / 197,0 / 197,0 / 196,8 → **196,9 MB** | **Marginal (absoluto): 196,9 MB**, igual que v1.1 (195,2) y que el base de hoy | `agm-none-ram-10-s66-{base,new}-r{1..4}-mvp10` |
| NFR-10 RAM frente a v1.1, mismos paneles | no subir > 10 MB | — | **+1,1 MB** | **Pasa** | ídem |
| NFR-7 restauración de 10 paneles (5 reaperturas + `kill-server`, × 4) | < 2 s | p50 por ronda 1206 / 1183 / 1230 / 1208 → media **1207** ms | 1208 / 1257 / 1339 / 1213 → media **1254** ms (p95 1262–1370; 10/10 con `claude`, mismos PID) | **Pasa** (+47 ms, +3,9 %) | `agm-none-restore-s66-{base,new}-r{1..4}` |
| FR-32 sin consolas (`noconsole.ps1`, 30 s) | 0 ventanas | — | cold **0**, killhelper **0**, 0 ajenas | **Pasa** (`wsl --shutdown` real: manual, §6) | `noconsole-s66-{cold,killhelper}` |

### 1.1 Investigación de NFR-1 (+20 % en «ventana visible»)
- El harness mide `CreateProcess` → primera ventana visible que **responde**. Esa cifra sube en los 4 pares alternados (base 169–179, v1.2 190–227). Sin embargo el **primer fotograma interno** (`internal_first_frame`) es 219,5 ms (base) frente a 220,8 ms (v1.2) y el **«ready»** (terminal listo) 238,7 frente a 238,3 ms (medianas de los 40 arranques de cada variante). El tiempo percibido hasta pintar y hasta poder teclear **no cambia**: en v1.2 la ventana aparece unos 40 ms más tarde pero el contenido llega a la vez (en la base la ventana vacía aparece antes del primer fotograma).
- En el escenario sin tmux (`--no-tmux`) el arranque es bimodal (≈300 / ≈700 ms) con cualquiera de los binarios por ruido de WSL/ConPTY del host y no discrimina (3 rondas × 3 variantes).
- Hipótesis probada y descartada: el `window_min_size` de la story 56 (build de la 66 con `window_min_size: None`, solo en la copia de Windows, no versionado): sin diferencia distinguible en ese escenario. Quedan sin bisecar: story 51 (tema), 53 (iconos), 54 (gramáticas `two-face`, +0,6 MB y `preload` tras el primer fotograma) y la propia estructura de ventana de GPUI. Los tamaños: `agcia.exe` base 23,5 MB → v1.2 25,5 MB (+2,0 MB).
- **Conclusión:** sin regresión del tiempo hasta primer fotograma ni hasta «ready»; el +35 ms es de la métrica externa «ventana responde». Se registra como **defecto de medición/arranque a bisecar** (backlog B1) y no como bloqueo: NFR-1 sigue «Pasa» con 90 ms de margen.
- NFR-6: el aumento de la media (0,016 → 0,05 %) es de 1 de 3 tandas del nuevo (r3: 43 renders frente a 17–27 en las demás; `wakeups=0` en todas): variación de la carga del host, muy lejos de 1 %.

### 1.2 Resaltado y ajuste de línea con 1 MB (FR-42, FR-43 b; `cargo test --release` en Windows)
| Caso | Resultado | Veredicto |
|---|---|---|
| Resaltado, primeras 200 líneas (lo que se ve al abrir), `.rs` 874 KB / `.py` 593 KB / `.xml` 878 KB | **7,0 / 6,8 / 3,5 ms** | **Pasa** (< 50 ms) |
| Resaltado de todo el archivo (en un hilo de fondo, por trozos; no bloquea la interfaz) | 898 / 1026 / 350 ms | Informativo; no hace falta el plan S89: el primer trozo ya está en < 10 ms y el resto llega por `CodeMsg::Chunk` |
| Ajuste de línea (`WrapMap::new`) de 1 MB (5453 líneas, 10 797 filas, incluye líneas de 4000 caracteres) a 100 y 60 columnas | **2,2 ms**; recalcular 1 línea 0,001 ms | **Pasa** (no congela) |
Bench nuevo: `wrap::tests::bench_wrap_1mb` (`#[ignore]`, medida); el de resaltado ya existía (`viewer::tests::bench_1mb`).

### 1.3 50 ciclos de maximizar/restaurar (FR-36; app real, 3 terminales, Ctrl+Shift+M, entrada real)
Private WS del árbol: 117,8 → 118,6 → 118,7 → 118,7 → 118,4 → **118,6 MB** tras 50 ciclos (ciclo 0, 10, 20, 30, 40, 50). **Fuga +0,8 MB (≤ 10 MB): Pasa.**

### 1.4 IBeam en reposo (FR-39 AC3)
Reposo con la app abierta: `wakeups=0` en todas las tandas de NFR-6 y con el panel de uso cerrado (§1.5).

### 1.5 Panel de uso (FR-46; ~1,28 GB de transcripts reales de `~/.claude`, 786 archivos, solo lectura, caché temporal propia)
| Caso | Resultado | Veredicto |
|---|---|---|
| Primera apertura (caché fría, indexa 1,28 GB) | 1525 ms (36 750 turnos, 103 tareas) | Informativo (> 1 s; solo ocurre una vez) |
| Reapertura con el helper vivo | **5 ms** (0 B leídos) | **Pasa** (< 1 s) |
| App y helper nuevos con la caché de disco caliente (`usage-v1.bin`, 285 KB) | **6 ms** | **Pasa** |
| Coste en reposo con el panel cerrado (45 s) | `wakeups=0`, renders 30→31 constantes | **Pasa** (0 wakeups) |
El tab «Trabajo» no se midió aquí (QA 65: 1,1 s con 11 proyectos). Captura omitida a propósito (contiene los datos de uso del usuario).

### 1.6 Decoración de estado y árbol de ~21 k nodos (FR-40 AC4, FR-48)
Repo WSL propio de 20 200 nodos (20 000 archivos, 200 carpetas): listado del árbol **34,9 ms** (v1.1: 37,4 ms), 152 ms desde que se abre el panel (v1.1: 161 ms); refresco de la decoración tras guardar/añadir/`git add`/borrar/`checkout`: **515–540 ms** de extremo a extremo (incluye ~50–100 ms del `wsl.exe` que lanza el cambio); sin sondeo. CPU en 10 s de reposo con el repo abierto: 62 ms (0,6 %) una sola muestra (base: 0 ms; ver backlog B2). La v1.1 no medía este caso: **sin regresión** en listado.

## 2. `scripts/check.sh` y calidad
`bash scripts/check.sh` completo: **EXIT 0** (build Windows del workspace, build WSL de helper/proto, tests de helper/proto/tree/core con `--include-ignored`, `dead_pane`, `qa24_respawn`, `panel_driver`, contraste y `no_literals` de `agm-theme` (NFR-8/9), `agm-theme` sin dependencias, `agm-core` sin gpui, `cargo deny check`: advisories, bans, licenses y sources ok). `dead_pane` (QA 56) y `agf::el_estado_real_del_repo` (QA 52) **pasaron** en esta ejecución. `check.sh` no incluye clippy: `cargo clippy --workspace --all-targets` (Windows) solo da **avisos** (estilo), sin errores, salvo un error de compilación de un test **corregido en la 66** (`tests/wsl_hostile.rs` no inicializaba `LayoutState::maximized`, campo de la story 56). Los tests de `agm-app` y el example `remote` solo compilan en Windows (preexistente).

## 3. FR-36…50: estado de cada AC

Leyenda: **OK** = verificado con evidencia en el informe QA indicado (e2e con entrada real en Windows salvo que se diga otra cosa); **manual pendiente** = no se pudo verificar sin el usuario (ver checklist §6). Los AC numerados siguen `docs/prd.md` §2c.

| FR | Story / QA | AC | Estado y evidencia |
|---|---|---|---|
| FR-36 maximizar y navegar | 56 · `docs/qa/56.md` | (1) maximizar el 2.º de 3 y restaurar proporciones; (2) siguiente/anterior con vuelta; (3) cerrar/crear con uno maximizado; (4) persistencia; (5) sin fuga | (1)–(4) **OK** (`docs/qa/56/*.png`, `maximizado-persistido.png`). (5) **OK**: 50 ciclos, ver §1.3. D3 (Ctrl+Alt+←/→ deja «C» en bash) es del `~/.inputrc` del usuario (documentado en el manual) |
| FR-37 recuperar terminal | 52 · `docs/qa/52.md` | modo copia + indicador, «Recuperar», cliente muerto, sin perder proceso/scroll | **OK** (gesto→recuperado ≈ 0,2 s). Camino «diálogo en pestaña oculta» solo por revisión de código. Rueda/clic derecho real: **manual pendiente** (§6) |
| FR-38 editor siempre en edición | 55 · `docs/qa/55.md` | (1) teclear al abrir; (2) binario/grande en solo lectura; (3) sin marca de modificado; (4) el foco no se roba | **OK** (D1 corregido: `OpenFile` daba el foco al editor). Paleta e Intro en el árbol en Windows: sin probar con entrada real (comparten código con el clic) |
| FR-39 cursor IBeam | 55 · `docs/qa/55.md` | (1) IBeam sobre el texto; (2) no en cabecera/divisor/botones; (3) sin wakeups | (1)(2) **OK** con `GetCursorInfo`; (3) **OK** (0 wakeups en reposo, §1.4). Aspecto real del cursor: **manual pendiente** |
| FR-40 iconos de color | 53 · `docs/qa/53.md` | (1) ≥ 15 tipos; (2) contraste ≥ 3:1; (3) `no_literals`; (4) sin regresión con 21 k | (1) **OK** (28 glifos); (2)(3) **OK** (`check.sh`, §2); (4) **OK** (iconos por extensión en O(1); árbol 21 k sin regresión, §1.6). Contraste en hover/selección no capturado (lo cubre la matriz automática); glifo de `.git` no visto: **manual pendiente** |
| FR-41 pegar desde fuera | 59 (árbol) y 60 (terminal/editor) · `docs/qa/59.md`, `docs/qa/60.md` | (a) árbol: `captura-….png`; (b) terminal: ruta insertada sin Intro, texto, archivos; (c) editor | **OK** con portapapeles sintético (CF_DIB/PNG/CF_HDROP); D1 de 59 y D1–D3/H1 de 60 corregidos. **Recorte real con Win+Shift+S: manual pendiente** (§6) |
| FR-42 resaltado | 54 · `docs/qa/54.md` | (1) ≥ 3 clases por lenguaje; (2) `.ps1`; (3) contraste ≥ 4,5:1; licencias | **OK** (test por lenguaje, capturas `ps1.png`, `scss.png`). 1 MB: §1.2 |
| FR-43 divisores y wrap | 57 (a/c) · 58 (b) · `docs/qa/57.md`, `docs/qa/58.md` | (a) divisor editor↔terminal; (c) divisor árbol↔principal; (b) ajuste de línea | **OK** (ratón y teclado reales). Wrap 1 MB: §1.2. No probado: DPI ≠ 100 %, `Alt+Z` (overlay de NVIDIA); **manual pendiente** |
| FR-44 botones visibles | 51 · `docs/qa/51.md` | (1) matriz de contraste; (2) `no_literals`; (3) captura | **OK**. Bandeja de permiso «Permitir/Denegar» solo verificada por código: **manual pendiente** |
| FR-45 cierre y no regresión | 66 · este documento | NFR sin regresión; 1 MB; 50 ciclos; informe | Ver §1 (veredicto por métrica) |
| FR-46 panel «Uso de IA y trabajo» | 63 (datos) · 64 (tab Uso) · 65 (tab Trabajo) · `docs/qa/63.md`, `64.md`, `65.md` | cifras S120/S121, rango, deltas, tab Trabajo, seguridad git | **OK** (cifras coinciden con recuento independiente; git hostil sin ejecución). Apertura y reposo: §1.5. Con los datos reales del usuario y el helper reinstalado: **manual pendiente** (§6) |
| FR-47 arrastrar a la terminal | 61 · `docs/qa/61.md` | rutas relativas/absolutas, Mayús, Explorador, bracketed paste | **OK** (D1 vendor OLE y D2 Mayús corregidos). Multiselección en el árbol no existe (AC1 con 3 archivos solo con 3 soltados). Soltar desde el **Explorador real: manual pendiente** (§6) |
| FR-48 decoración git | 62 · `docs/qa/62.md` | colores/letras, carpetas heredan, cabecera del visor, sin sondeo | **OK** (D1 corregido). Refresco en repo de 21 k: §1.6. Colores a ojo: **manual pendiente** |
| FR-49 menú Ayuda y manual | 67 · `docs/qa/67.md` | menú junto a Archivo, `Alt+H`/`F1`, manual y atajos | **OK** (primer clic 5/5; test de sincronía registro↔manual). `F1`/`Alt+H` y lectura del manual: **manual pendiente** |
| FR-50 recarga de archivos abiertos | 68 · `docs/qa/68.md` | (a) recarga automática; (b) banda con «Recargar»/«Mantener»; (c) borrado | **OK** (D1 IME y D2 `disk_gen` corregidos). IME real y combinación con `Alt+Z`: **manual pendiente**; con `claude` real editando un archivo abierto: **manual pendiente** |

## 4. Deuda residual y backlog (recogido de `docs/qa/51…68.md`)
**Defectos/observaciones nuevos de la 66**
- **B1** NFR-1: «ventana visible» +35 ms frente a v1.1 sin cambio en primer fotograma ni «ready» (§1.1); bisecar (stories 51/53/54/GPUI) si molesta.
- **B2** CPU en reposo con repo de 20 k abierto: 62 ms/10 s en una muestra (base 0): repetir con n ≥ 3 si se quiere descartar.
- **B0** NFR-4 absoluto «Marginal» (196,9 MB frente a < 150 MB; tolerancia ≤ 250), sin regresión frente a v1.1 (+1,1 MB); misma deriva de host que en `docs/v1-1-resultados.md`.
- **B3** Los releases sin `test-hooks` ignoran `AGM_HELPER_BIN`: las mediciones NFR usan el helper instalado; tras reinstalar el helper de v1.2 conviene repetir NFR-6/7 sin cambios de binario de app.

**Funcionalidad / UX**
- Multiselección en el árbol (arrastrar varios archivos a la terminal; FR-47 AC1 solo con 3 soltados) (61 O1).
- D3 de 61: un UNC de otra distro WSL no se rechaza en proyectos Windows. Rutas relativas al proyecto y no al cwd del shell (S124, 61 O2). `DragOver` del vendor fuerza COPY (61 O3).
- Pegado multilínea sin bracketed paste se ejecuta línea a línea: falta confirmación (60 O1). Ctrl+V con portapapeles lleno pega dentro de vim/nano: usar `#{alternate_on}` (alt-screen) (60 O2).
- Tablas del manual sin render ni alineación (67 D5); la prosa añadida en 67 D4 no la cubre el test de sincronía (67 D6).
- Banda de recarga: el botón «Recargar (descartar mis cambios)» se recorta con el visor < 250 px (68 D3); el log repite el aviso cada ~300 ms (68 D4).
- `ConPty::write` bloqueante con el pipe lleno (52 O4). La banda de modo copia tapa la última fila (52 O3). `Ctrl+Shift+R` no actúa con un diálogo visible (52 O2). El foco tras `Ctrl+Shift+D/E` vuelve al visor (56 O1).
- La ventana ya tiene tamaño mínimo (56/57); a 1280 px el árbol máximo baja del 50 % y el visor queda en 240 px con metadatos truncados (60). Documentar FR-43(c)/arquitectura §10 como `min(50 %, ventana − mínimos)` (56).
- Ajuste de línea: sin entrada en la paleta, `Alt+Mayús+Z` sin documentar en arquitectura y sin efecto con el foco en el árbol (58 S3/S4). Sin anillo de foco por teclado en botones sin `FocusHandle` (51 O3).
- «Trabajo»: sin selector de rango (64 D4); carga secuencial de proyectos (65 D1); con helper antiguo se pierde todo el tab (65 D2). Mensaje «Helper antiguo» repite `install-helper.sh` (64 D3).
- Glifo YAML (`e6a8`) se lee como aviso (53 O1). El PRD debe aclarar que lo ignorado por `.gitignore` no se lista y el atenuado solo se ve con ignore global (62 O1). El texto de `--licenses` resume las gramáticas: si el instalador necesita el texto íntegro, volcarlo (54 O2).
- Transcript duplicado entre archivos se contaría doble (63 O2; hoy 0 casos). `th::control_disabled` sin uso (51 O1).

**Sin probar con entrada real** (queda en el checklist): DPI ≠ 100 %, IME/preedit (68), AltGr en el editor (64), `Alt+Z` (58, 68), Mayús+clic derecho con ratón capturado (60), soltar sobre el Explorador real (61), apertura por paleta/Intro en Windows (55), bandeja de permiso (51).

## 5. Limpieza
Borrados al terminar: `C:\Users\angel\dev\agm-s66*` (con `target\`), `%TEMP%\agm-s66-*` (ejecutables, estados, capturas, caches), `/tmp/agm-s66*` (helper, repo de 20 k, caché de uso), mis sockets tmux (`s66m`, `s66i`, `s66nc`, `s66t`), mis `agcia.exe` y el `target/` del worktree. La instalación y el estado del usuario (`C:\Users\angel\AppData\Local\Programs\AGCIA`, su `state.json`, su helper, su caché `~/.cache/agcia`) **no se tocaron**.

## 6. Checklist manual para el usuario
Orden sugerido tras reinstalar (`scripts/install-helper.sh`, luego `agm-helper install-hooks` si faltan) y actualizar `agcia.exe`.
1. **Recorte real** (Win+Shift+S): pegar con Ctrl+V en el **árbol** (crea `captura-AAAA-MM-DD-HHMMSS.png` en la carpeta elegida) y en un **terminal con `claude`** (inserta la ruta sin Intro y `claude` la adjunta); también con clic derecho → Pegar y Ctrl+Shift+V.
2. **Cursor IBeam** sobre el texto del visor/editor; flecha en cabecera, gutter y divisor; mano en botones.
3. **Divisores**: arrastrar árbol↔principal y editor↔terminal (ratón y `Ctrl+Alt+←/→`), doble clic = ancho por defecto, y que se recuerdan al reiniciar.
4. **Colores**: iconos del árbol por tipo (rs, py, js/ts, md, json, toml/yaml, imágenes, carpetas, `.git`, `node_modules`), botones más visibles, y **colores git** (verde nuevo, naranja modificado, rojo borrado, atenuado ignorado; letra y color también en la cabecera del visor).
5. **Arrastrar a la terminal** desde el árbol y **desde el Explorador de Windows** (con y sin Mayús; a un shell y a `claude`).
6. **Maximizar y navegar**: botón y `Ctrl+Shift+M`, `Ctrl+Shift+AvPág/RePág`, clic en la lista; cerrar/crear estando maximizado.
7. **Recuperar terminal** tras provocar modo copia con la rueda del ratón o clic derecho (indicador y `Ctrl+Shift+R`); comprobar que no se pierde el proceso.
8. **Panel de uso** (`Ctrl+Alt+U`) con sus datos reales y el helper reinstalado: tarjetas, 7/30/90/Todo, tab «Trabajo» (rama, commits del día, stories) y que se cierra con Esc.
9. **Menú Ayuda** (`F1` desde cualquier foco, `Alt+H` fuera del terminal) y lectura del manual de usuario.
10. **Recarga de archivo abierto**: abrir un archivo sin cambios y que `claude` lo edite (recarga silenciosa); abrir uno con cambios sin guardar (banda «El archivo cambió en disco»); borrar el archivo desde fuera.
11. **`Alt+Z`** (ajuste de línea) frente al overlay de NVIDIA (si choca, reasignar o desactivar el overlay).
12. **DPI distinto de 100 %** (125–200 % y mixto): divisores, cabeceras, botones y recortes.
13. Heredado de v1.1 §4: `wsl --shutdown` real (sin ventanas de consola; el frío real tampoco se midió aquí), sesión externa real, soltar en VS Code, aprobar visualmente las capturas de `docs/qa/` (51–68).
14. Opcional: si molesta la «C» al pulsar `Ctrl+Alt+←/→` en bash, añadir a `~/.inputrc`: `"\e[1;7C": forward-word` y `"\e[1;7D": backward-word` (56 D3, ya en el manual).
