# Resultados de cierre de v1.3 (story 75)

2026-11-25, máquina de destino (S1). **Base = v1.2** (`19db9ba`, commit de la instalación de v1.2; release compilado desde ese commit, **no** el ejecutable instalado) frente a **v1.3** (master `cd9b4fa` + cambios de la 75), builds **release sin ganchos de test**, compilados en secuencia en una única copia de Windows (`C:\Users\angel\dev\agm-d75`, borrada al final) y ejecutados desde `%TEMP%\agm-d75-{base,new}`, **alternados** (base/nuevo/base/nuevo…). Estado, `LOCALAPPDATA` y sockets tmux propios (`agm-d75-*`); `claude` real en los escenarios de 6 y 10 paneles. **Ninguna medición inyecta teclas ni ratón**: los escenarios de v1.3 se conducen con `AGM_TEST_SCRIPT` (solo existe con `--features test-hooks`) y `tmux send-keys` a mis propias sesiones; las capturas son `PrintWindow`. Host: el usuario trabajando (carga de CPU del host 6–39 %, anotada en los logs); sin `wsl --shutdown` (frío real no medido). La app de prueba sí toma el primer plano al arrancar (como en la 66: «FG-propio» en NFR-2).

Scripts: `bench/s75-run.ps1` (orquesta NFR-1/2/4/6/7 y `noconsole` con `gate38.ps1`, `s75-cierre.ps1`, `s75-idle.ps1` —copias de `s66-*` con sockets `agm-d75-*`— y `noconsole.ps1`), `bench/s75-v13.ps1` (barras en reposo y con salida continua, RAM de imágenes, R39) y `throughput.ps1` (NFR-5). JSON, capturas y logs en `bench/results/v1-3/` (`logs/nfr.log`, `logs/v13.log`). Las mediciones de §1 y §2.1–2.2 se hicieron con el binario de v1.3 anterior al arreglo R38 de §2.3 (que solo cambia la reducción de imágenes > 32 MP, el texto del manual y dos filas del registro de atajos: nada que afecte a esas métricas); la fila «con el arreglo» de §2.3 usa el binario final.

> **Helper usado.** Los release sin `test-hooks` **ignoran `AGM_HELPER_BIN`**: base y nuevo usaron el **helper instalado del usuario** (v1.2: sin la feature `tmux` y con tope de lectura de 16 MiB). Por eso el release de v1.3 lleva la barra de la terminal en **modo degradado** (sin consultas por salida, §2.1). Lo propio de v1.3 que necesita el helper nuevo (barra fluida, R37, imágenes de 16–50 MB por WSL, R39) se midió con un **release `--features test-hooks`** (`%TEMP%\agm-d75-hooks`) y el helper release de esta rama, aislado (`AGM_HELPER_BIN=/tmp/agm-d75/helper-wrap.sh`, que antepone al PATH un `tmux` envoltorio que anota cada invocación para contar las consultas). Limitación: los ganchos añaden código de prueba al binario; el control «hooks sin helper» (degradado) da las mismas cifras que el release (§2.2), así que no sesgan.

## 1. NFR antes (v1.2) / después (v1.3)

| NFR | Objetivo | v1.2 (base, hoy) | v1.3 (hoy) | Veredicto | JSON |
|---|---|---|---|---|---|
| NFR-1 arranque, 3 pestañas/10 paneles `claude`, 10 templados × 4 rondas alternadas («ventana visible que responde») | < 300 ms p50 | p50 por ronda 211,9 / 199,5 / 188,4 / 243,3 → media **210,8** | 187,1 / 216,5 / 197,5 / 221,1 → media **205,5** | **Pasa** (−5,3 ms, −2,5 %). Primer fotograma interno p50 base 247/242/246/272, v1.3 242/238/249/255; «ready» base 272/267/267/295, v1.3 256/260/265/270: sin regresión | `agm-none-startup-s75-{base,new}-r{1..4}-mvp10` |
| NFR-2 latencia app (`--bench latency`, n=200 × 5) | < 10 ms | p50 1,540 / 1,601 / 1,670 / 1,606 / 1,632 → **1,610** | 1,642 / 1,474 / 1,568 / 1,025 / 1,668 → **1,475** | **Pasa** (−0,13 ms). Ambas variantes ~0,6 ms por encima de la 66 (0,97): deriva del host de hoy, igual en base y nuevo | `agm-none-latency-s75-{base,new}-r{1..5}` |
| NFR-6 CPU reposo, 6 `claude`, 5 min, n=3 alternado | < 1 % de núcleo | media **0,062 / 0,026 / 0,036 %**, p95 0,148–0,151 (`wakeups=0`, renders constantes) | **0,021 / 0,021 / 0,021 %**, p95 0,149–0,150 (`wakeups=0`) | **Pasa** | `agm-none-idle-s75-{base,new}-r{1..3}-claude6-run1` |
| NFR-4 RAM 10 paneles `claude` (Private WS, 60 s, 56 procesos) × 4 | < 150 MB | 197,3 / 197,1 / 196,8 / 197,1 → **197,1 MB** | 197,2 / 196,8 / 197,8 / 197,4 → **197,3 MB** | **Marginal (absoluto)**, igual que v1.2 (196,9 en la 66) | `agm-none-ram-10-s75-{base,new}-r{1..4}-mvp10` |
| NFR-10 RAM frente a v1.2, mismos paneles | no subir > 10 MB | — | **+0,2 MB** | **Pasa** | ídem |
| NFR-7 restauración de 10 paneles (5 reaperturas + `kill-server`, × 4) | < 2 s | p50 1341 / 1331 / 1343 / 1375 → media **1348 ms** | 1303 / 1343 / 1316 / 1404 → media **1342 ms** (p95 1351–1495; 10/10 `claude`, mismos PID) | **Pasa** (−6 ms) | `agm-none-restore-s75-{base,new}-r{1..4}` |
| NFR-5 salida masiva con tmux (`cat` 100 MB y `seq`, n=3) | ≥ 60 fps y p99 de frame < 16,7 ms | cat 146,7 fps, p99 12,65 ms, 13,7 MB/s; seq 139,7 fps, p99 13,56 ms | release (barra degradada): cat 138,3 fps, p99 13,46 ms, 13,4 MB/s; seq 162,1 fps, p99 12,12. **Barra activa** (hooks + helper nuevo), 2.ª y 3.ª tanda: cat 165,4 / 166,8 fps, p99 11,80 / 11,46 ms, 13,4 / 13,1 MB/s; seq 166,5 / 155,6 fps, p99 11,30 / 11,96 ms | **Pasa**, también con la barra activa (20–26 consultas por tanda, ≤ 1 cada 2 s). La **1.ª** tanda con barra activa dio 114 fps y p99 22 ms (8,8 MB/s) y no se reprodujo en dos repeticiones ni en el control degradado (167,7 fps, p99 11,6): se atribuye a carga del host | `agm-none-throughput-{cat,seq}-tmux-s75-{base,new,hooks,hooks-agm-helper,hooks-helper-wrap,hooks-degradado}` |
| FR-32 sin consolas (`noconsole.ps1`, 30 s) | 0 ventanas | — | cold **0**, killhelper **0**, 0 ajenas | **Pasa**. Hijo nuevo `wsl.exe … tmux display-message` (consulta de la barra en modo degradado con el helper antiguo): sin ventana | `noconsole-s75-{cold,killhelper}` |

Observación del arnés: en la ronda 4 de **base** (v1.2) `mvp.ps1` marcó «state.json cambió entre reaperturas (2/5 iguales)»; la restauración fue correcta (10/10 visibles, mismos PID). Es del binario base y no se repitió en v1.3; probablemente la ventana se movió o activó durante la ronda (host en uso).

## 2. Mediciones propias de v1.3

### 2.1 Reposo con barras (FR-57 AC, S148, R41) — `s75-v13.ps1 -What bars`
Escenario: 1 pestaña con **6 terminales bash con historial** (`seq 1 3000` en cada una a los 22 s), **árbol con barra** (202 entradas) y **editor con barra** (`largo.txt`, 4000 líneas, ajuste activo); ventana 1500×950; barras visibles y atenuadas (sin ratón encima). 60 s de asentamiento y 5 min de medida. Captura: `bench/results/v1-3/s75-bars-hooks.png`.

| Variante | CPU media (árbol de procesos) | renders en 5 min | wakeups (movimiento) en 5 min | consultas de tmux en 5 min |
|---|---|---|---|---|
| v1.2 base (release) | 0,026 % (p95 0,150) | 0 | 0 | — (sin barra) |
| v1.3 release (helper instalado: barra degradada) | 0,016 % (p95 0,150) | 2 | 0 | — (degradado: nunca por salida) |
| v1.3 hooks + helper nuevo (barra fluida) | 0,026 % (p95 0,150) | 0 | 0 | **0** |

**Pasa**: CPU < 1 %, 0 wakeups y 0 consultas de tmux en reposo, como v1.2. Los 2 renders del release en 5 min son un repintado aislado (no periódico; base y hooks: 0).

### 2.2 Salida continua (R37) y coste de la barra activa
Las 6 terminales imprimen `date` cada 0,1 s durante ~62 s (`send-keys` a mis sesiones); después, 60 s de calma.

| Variante | CPU app (árbol) | helper / servidor tmux | renders / wakeups en 50 s | consultas de la barra |
|---|---|---|---|---|
| v1.2 base | 8,49 % de núcleo | 0 / 0,21 % | 1061 / 0 | — |
| v1.3 release (degradado) | 8,47 % | 0 / 0,18 % | 1070 / 0 | 0 |
| v1.3 hooks + helper nuevo | **15,98 %** | 0,14 / 0,31 % | **2363 / 5955** | **2,62/s = 0,44/s por terminal** (≤ 0,5: una cada 2 s) |

- **R37 cumple**: como mucho una consulta cada 2 s por terminal visible, vía helper, con coste despreciable en helper y tmux; en la calma 0 renders/wakeups y 0 consultas salvo 5 en los primeros segundos (la salida que aún se escribía).
- **Hallazgo D1 (no bloqueante, §5)**: con salida continua cada consulta cambia el desplazamiento y la barra se **enciende y se apaga** (fundido de 150 ms tras 1 s), así que las 6 barras animan sin parar: ×2,2 renders, ~119 fotogramas/s de movimiento y **+7,5 puntos de CPU** de la app (8,5 → 16,0 % de un núcleo) con 6 terminales escupiendo texto a la vez. No afecta al reposo (§2.1) ni a NFR-5 con una terminal. VS Code no enciende la barra cuando solo crece el contenido.
- NFR-5 con barra activa: tabla de §1. La primera tanda «hooks» (114 fps, p99 22 ms) no se reprodujo: repetida con el helper directo (165,4 fps, p99 11,8 ms) y con el envoltorio contador (166,8 fps, p99 11,5 ms); el control «hooks sin helper» da 167,7 fps / p99 11,6 ms. Las tres tandas tuvieron la barra activa (20–26 consultas). Se toma como ruido del host.

### 2.3 Imágenes: RAM al abrir/cerrar (FR-56 AC1/AC4, R38) — `s75-v13.ps1 -What img`
Raíz Windows (`C:\Users\angel\dev\agm-d75-files`), release `test-hooks`, pasos `treeopen:<img>` / `eclose` por `AGM_TEST_SCRIPT`; muestreo cada ~2,4 s de la memoria privada del proceso, Private WS del árbol y memoria GPU compartida (contadores «GPU Process Memory»; iGPU: la textura vive en memoria compartida); bloqueo de la UI con `SendMessageTimeout(WM_NULL)`.

| Caso | Carga («lista») | Pico abierta (privada / GPU compartida) | Cerrada, estable (privada / GPU) | Crecimiento 1.er → último cierre | UI |
|---|---|---|---|---|---|
| Línea base (app recién abierta) | — | — | 98,8 MB / 31,8 MB | — | — |
| `noise30.png` 3200×3200, **30,7 MB**, 50 ciclos | p50 53 ms, máx 57 | 297 / 150 MB | 179,6 / 110,9 MB (**+80,6 / +79**) | **−0,1 MB** privada | ping máx 0,1 ms |
| `big100.png` 10000×10000 (**100 MP**), `resize(Triangle)` (master), 50 ciclos | p50 1517 ms, máx 3092 | **1842** / 403 MB | 346,4 / 277,6 MB (**+247 / +246**) | −2,5 MB | ping máx 0,1 ms |
| `big100.png` **con el arreglo de la 75** (`thumbnail_exact`), 20 ciclos | p50 **833 ms**, máx 1337 | **851** / 403 MB | 346,2 / 277,6 MB | −2,6 MB | ping máx 0,3 ms |

- **Sin crecimiento sostenido** en 50 ciclos: la memoria con la imagen cerrada es la misma del ciclo 2 al 50, así que NFR-4 no sube de forma sostenida. **Pasa.**
- **«Línea base ±10 MB» al cerrar: NO** (igual que en QA 74). Tras cerrar queda retenido ≈ **2 × el tamaño de la textura** (10 MP: +80 MB; 100 MP mostrada a 5656×5656 = 128 MB de textura: +247 MB): la mitad tras el 1.er ciclo y el resto tras el 2.º, y luego plano. La copia en CPU y la textura del atlas se liberan; lo retenido es del controlador D3D11 (staging de `UpdateSubresource` + textura reciclable; QA 74 riesgo (b)). Se mantiene la decisión de QA 74: **AC4 aceptado como «acotado, sin crecimiento»**, con backlog para bajarlo (D3, §5).
- **Decisión R38 (tope de 100 MP)**: el pico de 1,8 GB de memoria privada con 100 MP **superaba el presupuesto** de la arquitectura (≈ 400 MB transitorios). La causa no era el número de píxeles sino `imageops::resize(Triangle)` sobre el RGBA completo, que crea un intermedio en `f32` de ancho original × alto nuevo × 16 B (10000×5656×16 ≈ 0,9 GB). **Arreglo aplicado** en `agm-core::imgview::decode_raster`: reducción por promedio de área con `DynamicImage::thumbnail_exact` **antes** de pasar a RGBA → pico 851 MB (−54 %) y carga 1,5 → 0,8 s. Con esto **se mantiene el tope en 100 MP**: bajarlo a 64 MP solo rebajaría el pico otro ~35 % y rechazaría fotos legítimas de 64–100 MP; el pico es transitorio (hilo de fondo, se libera al crear la textura) y la UI no se bloquea. Promedio de área es el filtro adecuado para reducir; captura `bench/results/v1-3/s75-img-big100-vista.png` (degradado correcto, «mostrada a 5656×5656 · 6 %»). Tests de `imgview` en verde (incluida la reducción). Arquitectura §11.4 actualizada.
- **UI sin congelar** (FR-56 AC1): el hilo de UI respondió a `WM_NULL` en ≤ 0,3 ms en todas las muestras durante las cargas (la decodificación va en el hilo `agm-imagen`).

### 2.4 Carga de 50 MB por el helper frente a árbol/git (R39) — `s75-v13.ps1 -What r39`
Repo WSL propio (300 archivos + `noise50.png` 4100×4100, 50,45 MB), helper nuevo aislado. 5 veces: al empezar la carga de la imagen (paso `treeopen`) se crea un archivo en el repo y se mide desde ese instante (reloj de WSL) hasta la línea `git:` del log; y 5 veces sin carga, 3 s después de cerrarla.

| | refresco de git tras crear un archivo | UI (ping máx) |
|---|---|---|
| Con la carga de 50 MB en curso | 508 / 508 / 519 / 508 / 507 ms | ≤ 0,1 ms |
| Sin carga | 507 / 509 / 520 / 508 / 508 ms | 0 ms |

Carga de la imagen por el helper: 207 / 342 / 318 / 315 / 203 ms. **Sin retraso visible** del árbol/git: el refresco lo domina el antirrebote de ~0,5 s y la lectura de 50 MB cabe dentro de esa ventana. R39 cumple; el troceado de la lectura sigue en backlog por si se sube el tope.

## 3. `scripts/check.sh` y calidad

- `bash scripts/check.sh` (`AGM_WIN_DST=/mnt/c/Users/angel/dev/agm-d75`) al empezar (solo con el arreglo de `is_static`) y **otra vez con todos los cambios de la 75**: **EXIT 0 las dos veces, a la primera** (build Windows del workspace, build WSL de helper/proto, tests WSL de helper/proto/tree y `agm-core` con `--include-ignored` —635 tests, 0 fallos—, `dead_pane`, `qa24_respawn`, `panel_driver`, contraste y `no_literals` de `agm-theme` (NFR-8/9; sin tokens nuevos), `agm-theme` sin dependencias, `agm-core` sin gpui, `cargo deny`: advisories/bans/licenses/sources ok). Los intermitentes conocidos (`dead_pane`, `hook::un_unico_receptor_por_socket`) no fallaron.
- `cargo test -p agm-ui --features test-hooks` (Windows): **83 passed** (incluye la sincronía registro↔manual y la comprobación nueva de v1.3 del manual). `cargo test -p agm-core --lib` (WSL): 452 passed.
- **Clippy** (`cargo clippy --workspace --exclude agm-helper --all-targets`, Windows, solo informativo): **0 errores**, 60 avisos de estilo (13 «very complex type», `chunks_exact` con tamaño constante, `transmute` sin anotar…), preexistentes.
- **Aviso `is_static` sin usar** (`code_view.rs`, desde la 74): **corregido** (método eliminado; no tenía usos). Con `--features test-hooks` queda `NameInput::set_text` sin usar (`tree_view/name_input.rs:217`), preexistente.
- **Manual y registro de atajos**: `docs/manual-usuario.md` pasa a «versión 1.3»; sección nueva **«Barras de desplazamiento»** (aspecto y fundido, arrastre también fuera de la ventana, canal y `Shift`+clic, rueda, foco/selección/arrastre/divisores, imágenes) con **«Barra en las terminales»** (historial de tmux, modo copia, volver a la vista viva, sin barra en pantalla completa, **modo lento** con el helper antiguo y coste); «Imágenes» ya documentaba formatos, límites (50 MB/100 MP), zoom y atajos (story 74); solución de problemas: helper antiguo (barra lenta, imágenes de 16–50 MB) y «no puedo escribir tras usar la barra». Registro `agm-core::shortcuts`: **+2 atajos** que faltaban (`Shift+clic en la barra`, global; `Shift+rueda`, visor de imágenes) con sus filas en la guía. El test de encabezados exige ahora «## Barras de desplazamiento» y otro comprueba que el manual menciona barra de terminal, modo copia, modo lento (`DEGRADED_NOTICE`), imágenes, 100 megapíxeles, 50 MB y Ajustar.

## 4. FR-51…57: estado de cada AC

Leyenda: **OK** = verificado con evidencia en el informe QA/Dev indicado (e2e en Windows real con entrada inyectada a la ventana propia salvo que se diga otra cosa); **manual pendiente** = no se pudo verificar sin el usuario (checklist §7). Los AC numerados siguen `docs/prd.md` §2d.

| FR | Story / evidencia | AC | Estado |
|---|---|---|---|
| FR-51 barra común | 69 (`docs/qa/69.md`, `docs/qa/69/dev-e2e.txt`), 70, 72 | (1) sin barra ni hueco si cabe; aparece/desaparece sin parpadeo | **OK** (árbol que cabe: canal sin barra; expandir/colapsar `d01`, sin reajuste de columnas) |
| | | (2) pulgar proporcional (geometría) | **OK** (`agm-core::scrollbar`, 9 tests: tamaño, posición, clamp, extremos, paginación) |
| | | (3) arrastre de extremo a extremo; clic en canal pagina/salta | **OK** (Dev 69; QA 69: canal pagina 210–418, `Shift`+clic salta 296–503) |
| | | (4) arrastre fuera del área/ventana continúa hasta soltar | **OK** (Dev 69 fuera por arriba/abajo; QA 70 editor soltando fuera de la ventana, sin grab atascado) |
| | | (5) teclado/foco no cambian | **OK** (Dev 69: tras clic en el canal el texto llega al terminal con foco) |
| | | (6) selección / arrastre de archivo junto al borde no mueven la barra | **OK** (Dev 69, QA 70 `qa-arrastre-fila-a-terminal.png`, QA 72 `qa-seleccion-franja.png`). **Arrastre OLE desde el Explorador sobre la franja: manual pendiente**; **DPI ≠ 100 %: manual pendiente** |
| | | Reposo: 0 fotogramas/temporizadores (S148, R41) | **OK** (test `en_reposo_cero_fotogramas_y_cero_temporizadores`; §2.1 con 6 terminales) |
| FR-52 árbol | 69 (`docs/qa/69/dev-e2e.txt`) | (1) expandir → aparece, colapsar → desaparece | **OK** (raíz Windows y WSL) |
| | | (2) pulgar sigue rueda, teclado y «revelar» | **OK** rueda y teclado (Dev 69 `dev-05-teclado-arbol.png`); «Mostrar en el árbol» (story 74) solo por revisión de código (QA 74) |
| | | (3) arrastre con autoscroll y menú contextual con la barra visible | **OK** (`dev-07-tras-soltar.png`, `dev-08-menu-contextual.png`, QA 70 `qa-clic-derecho-arbol.png`). Clic derecho sobre la propia franja no abre menú (decisión QA 69, como VS Code) |
| FR-53 visor/editor | 70 (`docs/qa/70.md`, `docs/qa/70/*.png`) | (1) largo → barra, corto → ninguna | **OK** (`s2.png`, `s9corto.png`) |
| | | (2) wrap on/off y redimensionar recalculan | **OK** (`w2-wrap-off.png`, `s7resize.png`) |
| | | (3) cursor/búsqueda/ir a línea mueven el pulgar; arrastrar no mueve cursor ni selección | **OK** (test `CodeScroll`, `s5selmid.png`, `s6lectura.png`) |
| | | (4) convive con IBeam, recarga (FR-50) y git (FR-48) | **OK** (`s11banda.png`; la banda y la cabecera quedan fuera de la lista). Manual (`w4-manual.png`), uso (`s13uso-*.png`) y Panel (`s14panel*.png`) también con barra (S141/S153) |
| FR-54 terminal | 71 (`docs/qa/71.md`), 72 (`docs/qa/72.md`, `docs/qa/72/dev.md`, capturas `docs/qa/72/0*.png`) | (1) > 1 pantalla de salida → barra al fondo; sin historial no hay | **OK** (`01-barra-tras-seq.png`; less/vim sin barra `06`, `07`) |
| | | (2) arrastre navega el historial de tmux; soltar en el fondo → vista viva y se teclea | **OK** (QA 72: 5/5, con salida creciendo 8/8 + 10/10) |
| | | (3) Esc / `Ctrl+Shift+R` devuelven el pulgar al fondo | **OK** (`04-esc-pulgar-fondo.png`) |
| | | (4) maximizado y 3 divididos con barras independientes | **OK** (`08-tres-paneles.png`, `09-maximizado.png`) |
| | | (5) NFR-5 con la barra activa; sin consultas por fotograma ni en reposo | **OK** (§1 NFR-5 con barra activa; §2.1 0 consultas en reposo; §2.2 ≤ 1 cada 2 s con salida). Coste del fundido con salida continua: D1 |
| | | Con `claude` real (arrastrar durante su salida y teclear después) | **manual pendiente** (ni Dev ni QA 72 lo probaron: salida sintética) |
| FR-55 visor de imágenes | 73 (`docs/qa/73.md`), 74 (`docs/qa/74.md`, `docs/qa/74/dev.md`, capturas `docs/qa/74/*.png`) | (1) cada formato (png/jpg/gif/webp/bmp/ico/svg, alfa) | **OK** (raíz Windows y WSL, mismas dimensiones; `svg.png`) |
| | | (2) cabecera «W×H · tamaño» | **OK** |
| | | (3) ajustar/100 %/zoom; desplazamiento si no cabe | **OK** (`zoom-barras.png`; teclas, botones y Ctrl+rueda) |
| | | (4) WSL y Windows igual | **OK** |
| | | (5) sin edición ni guardado | **OK** (QA 74: `edicion=false`; Ctrl+E/Ctrl+S/texto no hacen nada) |
| | | (6) vista previa sin acumular; decodificación obsoleta descartada | **OK** (Dev 74; QA 74 riesgo (c): doble clic = 2 decodificaciones, aceptado) |
| | | (7) SVG sin scripts ni recursos externos | **OK** (QA 73: rutas/URL/`file://` rechazadas, `data:` acotado, filtros con presupuesto) |
| | | Nitidez del 100 % y SVG con DPI 125–200 % | **manual pendiente** |
| FR-56 robustez | 74 + esta story | (1) imagen de 30 MB sin congelar la UI | **OK** (§2.3: carga 53 ms, UI ≤ 0,1 ms; 100 MP en 0,8 s sin bloquear) |
| | | (2) 60 MB, PNG truncado, `.png` de texto → mensaje | **OK** (Dev 74, `truncado.png`, `enorme.png`) |
| | | (3) sobrescribir → recarga ≤ 2 s; borrar → aviso | **OK** (Dev 74 < 1 s, zoom conservado; QA 74 desde WSL) |
| | | (4) cerrar libera la memoria (línea base ±10 MB) | **Parcial, aceptado como «acotado»** (§2.3): CPU y atlas se liberan; el controlador retiene ≈ 2 × la textura sin crecer en 50 ciclos (D3) |
| FR-57 cierre | 75 (este documento) | NFR sin regresión, 0 wakeups con barras, RAM de imágenes, manual | §1, §2, §3 y manual (`docs/manual-usuario.md`: «Barras de desplazamiento», «Barra en las terminales», «Imágenes», solución de problemas y guía de atajos) |

## 5. Deuda residual y backlog (recogido de `docs/qa/69…74.md` y de esta story)

**Defectos/observaciones nuevos de la 75** (no se arreglan aquí salvo R38; vuelven como story si el orquestador lo decide)
- **D1 (media, rendimiento con salida)**: con salida continua la barra de la terminal se enciende y se apaga en cada consulta (cambio de desplazamiento): con 6 terminales con salida, renders ×2,2, ~119 fotogramas/s de fundido y **+7,5 puntos de CPU** de la app (§2.2). En reposo, 0. Propuesta: no pasar a `Full` cuando el desplazamiento cambia por historial nuevo estando al fondo (solo con gesto del usuario o al salir del fondo).
- **D2 (baja, helper antiguo)**: con el helper de v1.2 (el instalado hoy) la barra de la terminal queda **degradada**: no se actualiza con la salida (solo al pasar el ratón o al usar rueda/barra) y el arrastre se aplica al soltar. Se cura **reinstalando el helper** (manual: «Modo lento»); conviene reinstalarlo al instalar v1.3.
- **D3 (baja, RAM retenida por el controlador)**: tras cerrar una imagen quedan ≈ 2 × su textura en memoria compartida del controlador D3D11 (hasta +247 MB con una imagen ≥ 32 MP), sin crecer con más ciclos. FR-56 AC4 aceptado como «acotado». Opciones: subir la textura por bandas (staging pequeño), bajar `TEX_MAX_PIXELS` (32 → 16 MP: la mitad de retención, menos nitidez al 100 % en imágenes enormes) o `Trim` (QA 74: no ayuda).
- **D4 (baja, UI)**: con el visor estrecho (~580 px) la cabecera de una imagen grande recorta el nombre del archivo hasta «.» (captura `s75-img-big100-vista.png`: icono + «.» + «10000×10000 · 310,5 KB · mostrada a 5656×5656 · 6 %»); los metadatos deberían ceder antes que el nombre.
- **R38 resuelto aquí**: pico de 1,8 GB con 100 MP por el intermedio `f32` de `resize` → `thumbnail_exact` antes de RGBA (851 MB). Tope de 100 MP mantenido (§2.3).
- **B0** NFR-4 absoluto sigue «Marginal» (197,3 MB frente a < 150; tolerancia ≤ 250), sin regresión frente a v1.2 (+0,2 MB). **B3** (de la 66) sigue: las cifras NFR de release usan el helper instalado (v1.2). **B1** (de la 66, +35 ms en «ventana visible» de v1.2 frente a v1.1) no se ve hoy entre v1.2 y v1.3 (−5 ms).
- Arnés: `mvp.ps1` marcó una vez «state.json cambió» con el binario **base** (ronda 4); revisar si fue la ventana movida por el usuario.

**Pendientes de QA 69–74**
- Arrastre **OLE desde el Explorador** sobre la franja de la barra (69/70: el harness no lo logró). **DPI ≠ 100 %** (barras, 100 % de imagen y SVG; 69, 74). **`claude` real con la barra** de la terminal (arrastrar durante su salida y teclear después; 72).
- **`STAT` aditivo en el helper** (74 D2 residual): en WSL, un cambio externo del mismo tamaño en una imagen sin cobertura del watch no se detecta al enfocar; un tipo `STAT` (tamaño + mtime) lo cerraría.
- **Caché de la última decodificación** por `(ruta, sha)` (74 riesgo (c)): el doble clic decodifica dos veces.
- **RAM retenida por el controlador** (74 riesgo (b); D3 arriba).
- 71: `Cancel` fuera de modo copia hace entra/sale (parpadeo mínimo); el aviso de modo lento también salta en una caída temporal del helper. 72: con el helper caído la banda de modo copia puede tardar más (helper 3 s + `wsl.exe`); un soltar perdido (otra ventana captura el ratón) deja modo copia con banda (recuperable); rueda en `less` entra en modo copia de la pantalla alternativa (tmux 3.4, preexistente).
- 73: sombra de grupo de un SVG de ≥ 3000 px rechazada con `SvgTooComplex`; texto SVG con fuentes del sistema sin verificar. 69/70: clic derecho sobre la franja no abre el menú (decisión); `foreign_press` puede quedar activo tras un clic ultrarrápido hasta el siguiente movimiento (sin efecto observable); `motion::set_reduce(false)` global en un test.
- Aviso de compilación con `test-hooks`: `NameInput::set_text` sin usar (preexistente).
- El helper del usuario debe **reinstalarse** para la barra fluida y para imágenes de WSL de 16–50 MB.

## 6. Limpieza

Borrados al terminar: `C:\Users\angel\dev\agm-d75` (copia de compilación con su `target\`), `C:\Users\angel\dev\agm-d75-bench` (scripts y resultados, ya traídos a `bench/results/v1-3/`), `C:\Users\angel\dev\agm-d75-files` (imágenes de prueba), `%TEMP%\agm-d75-*` (ejecutables, estados, logs), `%TEMP%\agm-test-state06`/`agm-test-local06` de `throughput.ps1`, `/tmp/agm-d75*` (helper, envoltorio, imágenes, repos, fuente de la base), `/tmp/agm100m.txt` (creado por `throughput.ps1` en esta sesión), mis servidores tmux (`agm-d75-*`, siempre con `-L`) y el `target/` del worktree. La instalación del usuario (`C:\Users\angel\AppData\Local\Programs\AGCIA`, su `agcia.exe` en marcha, su `state.json`, su helper `~/.local/bin/agm-helper`, `~/.cache/agcia`, `~/.claude*`) **no se tocó**.

## 7. Checklist manual para el usuario

Orden sugerido tras reinstalar el helper (`bash scripts/install-helper.sh` en WSL, imprescindible para la barra fluida de las terminales y para imágenes de WSL de 16–50 MB) y actualizar `agcia.exe`.
1. **Árbol**: expandir carpetas hasta que aparezca la barra, colapsar y que desaparezca; pasar el ratón (se ve entera y se atenúa al segundo), arrastrar el pulgar (también saliendo de la ventana), clic en el canal y `Shift`+clic; teclado y rueda con la barra visible; menú contextual y arrastrar un archivo a la terminal cruzando la franja.
2. **Editor con ajuste de línea**: un `.md` largo con `Alt+Z`/`Alt+Shift+Z` activado y desactivado (la barra se recalcula), redimensionar la ventana, buscar/mover el cursor (el pulgar sigue) y arrastrar el pulgar (el cursor no se mueve). Igual en el **manual** (`F1`) y en el **panel de uso** (`Ctrl+Alt+U`) y el **Panel**.
3. **Terminal con `claude` real**: con una conversación larga, subir con la rueda y con el pulgar mientras `claude` escribe; soltar abajo del todo y teclear (no debe quedar bloqueada); `Esc` y `Ctrl+Shift+R` en modo copia; con 3 terminales divididos y con uno maximizado (`Ctrl+Shift+M`), barras independientes. Con el helper antiguo debe salir una vez «Barra de la terminal en modo lento…»; tras reinstalarlo, no.
4. **Imágenes**: abrir un archivo de cada formato (png con transparencia, jpg, gif, webp, bmp, ico, svg) en un proyecto de WSL y en uno de Windows; una imagen grande (p. ej. una foto de 6000×4000) y una > 50 MB o > 100 MP (mensaje con «Abrir como texto»/«Mostrar en el árbol»); un PNG corrupto; un SVG con texto.
5. **Zoom y desplazamiento**: `+`, `-`, `0`, `1`, botones Ajustar/100 %/−/+, `Ctrl+rueda` alrededor del puntero, `Shift+rueda`, arrastrar la imagen y las dos barras. Comprobar la nitidez al 100 %.
6. **Cambios desde fuera**: sobrescribir una imagen abierta desde otro programa (se recarga sola y conserva el zoom) y borrarla (banda «Borrado en disco»).
7. **Sin regresiones**: divisores árbol↔principal y editor↔terminal (en su borde manda el divisor, no la barra), arrastrar archivos desde el árbol y **desde el Explorador de Windows** sobre una zona con barra (también sobre la franja), vista previa con clic simple.
8. **DPI distinto de 100 %** (125–200 % y mixto): barras (grosor, agarre), imágenes al 100 % y SVG.
9. Heredado de v1.2 (`docs/v1-2-resultados.md` §6) que siga pendiente.
