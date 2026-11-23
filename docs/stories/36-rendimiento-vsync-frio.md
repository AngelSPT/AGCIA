# 36 — Rendimiento: vsync de GPUI y medidas de arranque en frío/NFR-5
**Objetivo:** dar margen a NFR-2/3 con el parche de vsync y cerrar las mediciones pendientes.
**Cubre:** FR-19 (vsync, frío real, NFR-5), A11.
**Dependencias:** 22 (latencia de fuente medida), 23. Hito v1-09; en paralelo con la 35.
**Alcance — incluye:**
- Vendorizar/parchear `gpui-pre-windows` (licencia Apache-2.0 verificada con `cargo deny`): cadena de intercambio con `FRAME_LATENCY_WAITABLE_OBJECT` (latencia de fotograma 1) manteniendo el vsync bajo demanda. Aceptación solo por medición.
- Medición de arranque en frío real tras reiniciar Windows (con caché evictada) y templado; NFR-5: investigar las paradas `max_frame_ms` de 300-340 ms («sin artefactos»).
- Medición de NFR-7 hasta que `claude --continue` esté listo (backlog 15 #4).
- Fijar `LOCALAPPDATA` de prueba en `startup.ps1`, `idle.ps1`, `ram.ps1`, `altscreen/visual/throughput.ps1` (backlog), sin tocar el estado real.
**No incluye:** cambios visuales.
**Criterios de aceptación**
- Given el parche, When corre `--bench latency` (n ≥ 200), Then NFR-2 app p50 < 10 ms con holgura ≥ 1 ms y NFR-6 sigue < 1 % (`idle.ps1`, n = 3); si no, se revierte y se documenta.
- Given un reinicio real de Windows, Then NFR-1 en frío queda medido y citado (JSON) aunque supere el objetivo.
- Given `cat` de 100 MB, Then no hay paradas > 100 ms en 20 repeticiones o queda documentada la causa.
- Given cualquier script de `bench/`, Then el hash de `%LOCALAPPDATA%\agm` real no cambia.
**Cómo verificar:** JSON en `bench/results`; `cargo deny check licenses`; hash del estado antes/después.
**Notas de arquitectura:** §8.4 (latencia/vsync), A11, R8.

**Observaciones de QA 35 (docs/qa/35.md):** en Windows cada handle abierto sobre un directorio bloquea el rename de su padre: no añadir watches por directorio ni nuevos consumidores de `full` sin tope. Modo degradado (> 8000 dirs) no ve profundidad ≥ 2 y emite `full` cada ≤ 3 s; aviso solo en log (valorar marca discreta en UI). Con ráfaga sostenida, cada vuelta al recursivo hace un recorrido completo (O8). Rename inmediato tras `Cmd::New` puede dar Acceso denegado < 0,5 s (O9).
- **De QA 23 (docs/qa/23.md, ronda 2):** NFR-2 app p50 13,9 ms (base 13,2 hoy; +0,7 ms por la 23) y 2 de 10 rondas del binario nuevo cayeron a ~38 ms (modo lento): investigarlo junto con el parche vsync.
- **De QA 34 (docs/qa/34.md):** tecla→pintado del editor ~18 ms (p99 ~34) frente a ~12 ms del terminal: un frame extra por cadencia de GPUI; reevaluar con el parche vsync. Revisar también `focus_now` (tabs.rs), que re-enfoca a 10/60/200 ms porque GPUI desenfoca tras cerrar diálogo/paleta: buscar la causa y quitar el parche si es posible.

## Resultados del Dev (ronda 1)
Entorno: portátil híbrido (monitor a 180 Hz por DWM, `DwmFlush` 5,55 ms), copia `agm-dev36`, binarios `dev36-base` (master) y `dev36-new`, estado y sockets de prueba (`dev36*`), JSON `bench/results/*dev36*`. Carga del host anotada en cada salida de `gate36.ps1` (7-28 % entre rondas; otro Dev compilando a ratos). Las rondas se alternaron base/nuevo/control (`AGM_FLWAIT=0` = el mismo binario con el parche apagado).

**Hallazgo central (explica el «modo lento» y el NFR-5 en 30 fps): GPUI limita a ~30 fps los fotogramas de una ventana que NO es la activa** (`inactive_frame_interval` = 33,3 ms en `gpui-pre`, `platform.rs:2806`; también `low_power_frame_interval` con el modo de bajo consumo). Una app lanzada por un script en segundo plano suele quedar inactiva, y la medición sale en «modo lento» sea cual sea el código: `--bench latency` ~32-39 ms (base 39,6 / nuevo 32,4 en las rondas inactivas), `--bench throughput` 30 fps con p99 34-39 ms (también con el binario de la story 15 de hoy: 30,4 fps, así que no es una regresión del código). Con la ventana activa (`bench/fgkeep.ps1` la mantiene delante si el usuario lleva ≥ 8 s sin tocar nada) todo vuelve a la normalidad. Es un artefacto de medición, no del uso real (cuando se teclea, la ventana está activa). Los QA anteriores midieron en una u otra fase sin saberlo.

### Parche vsync (A11): ACEPTADO
Implementación (`vendor/gpui-pre-windows`, `AGM PATCH (story 36)`): cadena con `FRAME_LATENCY_WAITABLE_OBJECT` + `SetMaximumFrameLatency(1)`; el hilo vsync (siempre bajo demanda) espera al objeto de la cadena en vez de `DwmFlush`, y solo si hay un `Present` pendiente (el objeto es un semáforo: la primera versión, que esperaba siempre, lo agotaba y dio 55 ms). Detalles y riesgos en `vendor/README.md`. `cargo deny check` en verde (Apache-2.0).

| Medida | Base (master) | Nuevo | Criterio |
|---|---|---|---|
| NFR-2 `--bench latency`, n = 200 × 14 rondas = 2800 por variante, ventana activa: **app p50** (mediana de rondas; rango) | **12,37 ms** (12,08-12,50) | **0,72 ms** (0,67-1,60) | < 10 ms con holgura ≥ 1 ms: **pasa** (holgura 9,3 ms) |
| app p95 (mediana de rondas) | 13,45 ms | 1,26 ms | |
| Control mismo binario con `AGM_FLWAIT=0` (10 rondas) | 12,53 ms (12,19-13,55) | | confirma que la mejora es del parche |
| Rondas con la ventana inactiva (modo lento GPUI) | 39,6 / 39,7 ms | 32,4 / 32,5 ms | throttle de GPUI a 33 ms: no depende del parche |
| NFR-6 `idle.ps1`, n = 3 × 5 min alternado (media % de un núcleo) | 0,224 / 0,026 / 0,005 | **0,010 / 0,010 / 0,016** | < 1 %: **pasa** |
| NFR-1 templado (`startup.ps1`, 5 rondas × 10 alternadas; mediana de p50 de ventana) | 152,8 ms | 155,0 ms | < 300 ms: sin cambio (Δ +2 ms, ruido) |
| NFR-5 `cat` 100 MB con tmux, 20 reps, ventana activa | 180 fps, p99 6,5 ms | 365 fps, p99 3,9 ms | ≥ 60 fps y p99 < 16,7 ms: pasa ambos |
| Editor: tecla → pintado, 1 MB, 300 teclas (`gate34 perf`, ventana activa) | 8,8 ms (p99 32,1) | 4,4 ms (p99 5,9) | |

Matiz importante: la métrica `app` termina al acabar el **pintado**, antes de `Present`. La ganancia real hasta la pantalla es quitar la espera previa al siguiente vblank (de media medio intervalo, ~2,8 ms a 180 Hz; ~8 ms a 60 Hz), no los 11,7 ms que sugiere la cifra; no hay medición de fotones. Efecto colateral: con salida masiva el terminal pinta al doble de la tasa de refresco (365 fps frente a 180): más CPU/GPU durante ráfagas, sin ganancia visible (NFR-6 no lo cubre; vigilar).

### Frame extra del editor (QA 34)
No es un frame extra de GPUI: `tecla-a-pintado` del editor = coste del fotograma (~4,2 ms: render + lienzo de 1 MB) + la espera previa al vblank que quitaba el parche. Con el parche 4,4 ms (≈ el fotograma). Los ~18 ms y p99 ~34 de QA 34 eran la espera + (en varias corridas) ventana inactiva (33 ms).

### `focus_now` (tabs.rs): se conserva, con telemetría
La causa NO es de la ventana de Windows (`is_window_active()` es true). Medido con teclado real (`gate34 focusreal`, diálogo y paleta, 5 casos): sin `focus_now` el teclado se pierde (2 de 2 FALLOS: «z» y Ctrl+S no llegan al editor); con él, el intento de 10 ms siempre encuentra el visor desenfocado y lo enfoca, y los de 60/200 ms ya no hacen nada. Un registro de render muestra que tras el render de restauración (`focus_pending`, que enfoca el visor) el siguiente render ya no lo tiene enfocado con «algo» enfocado: otro elemento toma el foco entre ambos. No se halló el origen en el lado de la app (el `DialogView` no tiene `FocusHandle`; en `gpui-pre` `release_dropped_focus_handles` solo desenfoca si el manejador soltado era el enfocado). Quitarlo rompe el teclado, así que se conserva; ahora solo anota en el log cuando un intento tuvo que enfocar (`foco-ahora: ...`), para saber en producción si 60/200 ms hacen falta. Candidato para QA/otra story: reducir a un solo intento a 10 ms (no probado bajo carga).

### NFR-5 (paradas `max_frame_ms` de 300-340 ms)
No reproducidas: `cat` de 100 MB con tmux, 20 repeticiones, ventana activa: max_frame_ms ≤ 11 ms salvo una de 39 (nuevo) y una de 62 (base); 0 paradas > 100 ms (nuevo, con el registro de paradas añadido a `--bench throughput`: campo `stalls`). En ventana inactiva el máximo es ~34-52 ms (el throttle). Las paradas de la story 15 no aparecen con ninguno de los binarios hoy; sin causa que atribuir, se deja el instrumento (`stalls` en el JSON: desplazamiento, intervalo y duración del paint previo/siguiente) para cazarlas si vuelven.

### NFR-7 hasta que `claude --continue` esté listo (`bench/nfr7.ps1`, WSL, socket `dev36n`)
1 panel: p50 845 ms (n = 3). **10 paneles a la vez: último listo p50 3,1 s** (rondas 2,3-3,8 s; primero 1,35-1,6 s) > 2 s; la causa es la carga simultánea de 10 `claude` en WSL. NFR-7 «contenido visible» (mvp.ps1) se mantenía en 1,47 s: la restauración de la app cumple, el TUI de claude tarda más en estar listo con 10 a la vez. JSON `agm-none-nfr7-dev36-{1p,10p}.json`.

### Aislamiento del estado y arranque en frío
- `startup/idle/ram.ps1` llaman a `Use-TestState` (common.ps1: LOCALAPPDATA y AGM_STATE_DIR de prueba, aborta si LOCALAPPDATA sigue siendo el real); `altscreen/visual/throughput.ps1` fijan LOCALAPPDATA de prueba. Hash de `%LOCALAPPDATA%\agm` real (sha256 de los sha256 de todos sus ficheros, ordenados): `c90ff7ec…bef92b` al empezar y al terminar (sin cambios; tras `idle` y antes de `startup` también).
- **Pendiente del usuario: frío real tras reinicio de Windows** (no se reinició el equipo). Preparado `bench/cold.ps1`: reiniciar, no abrir nada, y en los 2 primeros minutos ejecutar `powershell -NoProfile -ExecutionPolicy Bypass -File C:\Users\angel\dev\agm\bench\cold.ps1 -Exe <agcia.exe>`; mide 1 frío + 10 templados con estado de prueba, avisa si pasaron > 10 min desde el arranque y deja `agm-none-startup-cold-*.json`. Templado hoy: 155 ms (ventana) / 163 ms (primer frame).

## Seguimiento D1 de QA 36 (límite al refresco en ráfagas)
`vsync.rs`: con carga continua (≥ 3 liberaciones seguidas separadas < 2 intervalos) el hilo vuelve a `DwmFlush` (un fotograma por vblank); tras reposo o con una tecla aislada no espera. Primera versión (umbral «último frame < 4 intervalos») dejó el p50 en 6,4 ms porque los repintes que siguen a una tecla contaban como carga continua; corregida con el contador de racha. Medido con ventana en primer plano (`fgkeep`/`cap36.ps1`), host con 5-19 % de carga, alternando master-pre-parche/nuevo (2 bloques × 10 reps):

| | base (pre-parche) | nuevo con límite | sin límite (ronda anterior) |
|---|---|---|---|
| NFR-5 `cat` 100 MB tmux, fps p50 | 180 | 180 | 365 |
| CPU del proceso en la prueba (% de un núcleo, `cpumon.ps1`) | 44,6 / 45,4 | 44,7 / 45,6 | ~94 (QA) |
| tiempo total p50 | 5,7 s | 5,7-5,8 s | |
| paradas > 100 ms | 0 | 0 (max_frame ≤ 12 ms salvo 1 de 11-40 ms) | |
| NFR-2 app p50, 5 × n=200 | 11,87 ms | 0,68-0,73 ms (p95 1-6,5) | 0,72 |
| NFR-6 idle (3 × 5 min, % de un núcleo) | 0,016 / 0 / 0,016 | 0 / 0,005 / 0,005 | |
| editor tecla→pintado (`gate34 perf`) | 8,5 ms (parche apagado) | 4,4 ms (p99 5,5) | |

Una primera pasada (con el host cargado por otros Dev) dio repeticiones lentas de 27-40 s en el binario nuevo; repetida con el host tranquilo no se reproduce (totales idénticos a la base). Los JSON de idle de esta ronda se borraron por error al limpiar intermedios (cifras copiadas de la consola; no hay JSON). GPU no medida.
