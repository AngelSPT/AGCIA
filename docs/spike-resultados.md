# Resultados del spike de rendimiento

## 0. Decisión

Stack elegido: **Rust + GPUI + `alacritty_terminal`**; terminales por ConPTY + tmux en el MVP, helper en WSL para árbol/eventos desde v1 (PTYs del helper en v2). Gate previo: teclas muertas del español. Detalle, tabla de NFR y riesgos en [`spike-decision.md`](spike-decision.md).

> Estado: **pausado por el usuario el 2026-11-18** (≈ día 1 del timebox de 10 días); reanudado el mismo día para arranque, throughput y latencia a/b, de nuevo para RAM, CPU en reposo, NFR-7 y la línea base de Windows Terminal, y por último para el árbol vía helper, la verificación visual de `claude`, la causa de la CPU en reposo de GPUI y las NOTAS.
> Datos brutos: `spike/bench/results/*.json`. Método y convenciones: `spike/README.md`.
> PC: Windows 11 build 26200, Core 9 270H, RTX 5070 Laptop, 32 GB; WSL2 Ubuntu 24.04, tmux 3.4, Claude Code 2.1.327.
> Todas las cifras: build release, p50 / p95 en ms, n = 10 (arranque, árbol), 200 (latencia; 600 por ruta en `claude` a/b) o 5–10 (throughput, ver §2).

## 1. Qué está construido

| Pieza | Estado |
|---|---|
| `agm-helper` (Linux, PTYs nativas, protocolo binario por stdio; `spike/helper/PROTOCOL.md`) | Funciona; instalado en `~/.local/bin/agm-helper`. Ahora también `ListTree` (crate `ignore`) y `Watch` (inotify, crate `notify`) |
| F1 `spike-gpui` (GPUI + alacritty_terminal, rutas a y b, árbol, 6 terminales) | Compila en Windows y renderiza `claude`. **Punto de control superado** |
| F2 `spike-tauri` (Tauri v2 + xterm.js WebGL, ruta a) | Compila y funciona; benchmarks parciales |
| `spike/bench/*.ps1` (startup, ram, idle, wt) | Ejecutados todos (RAM, idle, startup y throughput de WT, NFR-7). Dos correcciones en esta sesión, ver §2 "Notas de método" de RAM e idle |
| `NOTAS.md` de gpui y tauri | Escritas (`spike/gpui/NOTAS.md`, `spike/tauri/NOTAS.md`) |
| `spike/bench/visual.ps1`, `altscreen.ps1`, `idle-breakdown.ps1` | Nuevos: verificación visual, alt-screen con/sin tmux y CPU en reposo por proceso |

## 2. Resultados medidos

### Latencia interna (definición unificada, medida 2026-11-18)

Misma definición en GPUI y Tauri; tecla inyectada en el manejador de teclado de la app (sin SO), 200 pulsaciones tras calentamiento, build release, p50 / p95 en ms:

- **t0**: la tecla entra en el manejador de teclado de la app.
- **t1**: el `read()` del proceso Rust devuelve el trozo que contiene el eco (pipe de ConPTY o stdout del helper), antes de parsear o enviar por IPC.
- **t2r** (fin de render en CPU): GPUI = fin de la construcción de escena (paint) del frame con el eco; Tauri = primer callback rAF tras parsear el eco en xterm (corre después del render de xterm de ese frame).
- **t2p** (aproximación a Present): empieza el frame siguiente. GPUI = callback `Window::on_next_frame` pedido en ese paint (gpui-pre 0.3.12, corre al inicio del siguiente tick, antes de dibujar); Tauri = un rAF más.
- Total = t2p − t0. No incluye GPU real, Present ni compositor DWM.

| Candidato / ruta | Escenario | **Total t0→t2p** | t0→t1 | t1→t2r | t2r→t2p |
|---|---|---|---|---|---|
| GPUI a (ConPTY) | bash sin tmux | 8,8 / 11,8 | 0,4 / 0,7 | 2,7 / 5,7 | 5,8 / 6,0 |
| GPUI b (helper) | bash sin tmux | 9,0 / 11,7 | 0,4 / 0,6 | 2,9 / 5,7 | 5,8 / 6,0 |
| Tauri a (ConPTY) | bash sin tmux | **6,7 / 10,4** | 1,3 / 3,7 | 0,7 / 1,0 | 4,4 / 7,6 |
| GPUI a (ConPTY) | bash + tmux | 9,5 / 12,0 | 0,6 / 0,8 | 3,3 / 5,6 | 5,8 / 6,0 |
| GPUI b (helper) | bash + tmux | 9,4 / 11,6 | 0,6 / 0,8 | 3,6 / 5,5 | 5,3 / 5,6 |
| Tauri a (ConPTY) | bash + tmux | **7,0 / 11,4** | 1,2 / 1,9 | 0,7 / 3,9 | 4,9 / 8,1 |
| GPUI a (ConPTY) | `claude` | 13,8 / 18,8 | 5,0 / 9,2 | 3,4 / 5,9 | 5,2 / 5,6 |
| GPUI b (helper) | `claude` | 13,3 / 16,4 | 4,6 / 8,8 | 3,1 / 5,7 | 5,2 / 5,6 |
| Tauri a (ConPTY) | `claude` | 13,1 / 16,3 | 5,1 / 6,4 | 1,0 / 2,3 | 6,5 / 9,8 |

Subtramos propios (p50 / p95, dentro de t1→t2r): GPUI t1→eco parseado en la rejilla ≈ 0,01 / 0,01 ms (en todos los casos); Tauri t1→llegada al frontend por IPC 0,29 / 0,48 (bash), 0,27 / 0,66 (tmux), 0,49 / 1,39 (`claude`); Tauri t1→eco parseado por xterm 0,38 / 0,57, 0,37 / 0,84 y 0,62 / 1,49. Todos los JSON traen además las series y p50/p95 de cada tramo (`t0_t1`, `t1_t2r`, `t2r_t2p`, `t1_t2p`, `t1_parsed`, y `t1_arrive` en Tauri).

**Calibración de relojes (Tauri)**: t0 se toma en JS (`performance.now`) y t1 en Rust (`Instant`, QPC). Offset = tiempo Rust − punto medio JS de 50 `invoke("elapsed_ms")`, quedándose con el de RTT mínimo (RTT mín. 0,6–0,8 ms, p50 ≈ 0,9 ms). Error acotado a ±RTT/2 ≈ **±0,3–0,4 ms** (más la resolución de `performance.now`, ~0,1 ms, y cualquier asimetría del IPC no medible). Recalibrando al final de cada ejecución el offset derivó ≤ 0,04 ms (ambos relojes son QPC). El error afecta solo a t0→t1 y t1→t2r (con signo contrario); no al total ni a t2r→t2p ni al reparto PTY/IPC dentro de Rust.

**Lectura** (con la cautela de que t2p es una aproximación):
- Dentro de `claude` **hay empate técnico** (13,1–13,8 ms p50; p95 16–19): domina el tramo PTY/WSL (t0→t1 ≈ 5 ms p50, hasta 9 ms p95 con ConPTY), igual en ambas apps. El render no desempata.
- En bash, Tauri sale ≈ 2–2,5 ms mejor en p50 (6,7–7,0 vs 8,8–9,5), pero con p95 parecido (10–11 vs 12). Es un reparto distinto del tiempo: Tauri paga más en t0→t1 (1,2–1,3 ms, tecla → IPC → Rust → PTY; GPUI 0,4–0,6 al vivir todo en un proceso) y mucho menos en t1→t2r (0,7 vs 2,7–3,6 ms: el rAF de WebView2 llega casi en cuanto xterm parsea; en GPUI el frame espera al siguiente tick del pacer de frames tras despertar).
- t2r→t2p vale ≈ un periodo de frame (≈ 5–6 ms; el monitor parece ir a ~165 Hz) en ambos: es parte de la definición (frame siguiente), no una latencia real adicional; sirve para comparar, no como coste absoluto. Quitándolo, la latencia "hasta fin de render CPU" es GPUI ≈ 3–3,7 ms (bash) / 8,5 (`claude`) y Tauri ≈ 2 ms / 6,2.
- Ruta a vs ruta b (GPUI) en `claude`, repetido con **n = 600 por ruta** (4 bloques alternados a/b/a/b de 300 pulsaciones, cada bloque con tmux y los 6 `claude` recién arrancados, 0 timeouts): a = 13,66 / 18,14 ms (bloques 13,57 y 13,69 de p50), b = 13,96 / 17,53 ms (14,12 y 13,84). Diferencia b − a: **p50 +0,3 ms (+2,2 %; IC 95 % bootstrap −0,003…+0,58 ms)**, **p95 −0,6 ms (−3,3 %; IC −2,4…+0,4 ms)**, medias iguales (13,93 vs 13,94), Mann-Whitney z = −1,06 (no significativo). Tramos idénticos (t0→t1 p50 4,3 vs 4,4 ms). **La ventaja de b era ruido**: no hay diferencia, y con el criterio del brief §5 (iii) —b "gana claramente" si la p50 es ≥ 30 % o ≥ 10 ms menor— queda a ≈ 0 % y ≈ 0 ms. La ruta b **no** se promueve a MVP por latencia; queda en v2. (El segundo requisito del criterio, restos/parpadeo de `claude` con a, sigue sin verificar a ojo; es irrelevante mientras no cumpla el primero.) Los datos por bloque: `spike/bench/results/gpui-{a,b}-latency-claude-blk{1..4}.json`.
- Tanto GPUI como Tauri cumplen holgadamente el objetivo interno < 10 ms en bash; en `claude` ninguno (13–14 ms p50) por el tramo PTY.

### Arranque (GPUI separado de WSL; medido 2026-11-18)

Marcas internas con QPC (`Instant`) desde `main()`; `cp→main` es el tiempo entre `CreateProcess` y `main()` (`GetProcessTimes`, p50 21–27 ms) y se suma para dar la cifra "desde CreateProcess". n = 10 templados + 1 frío por celda (`startup.ps1`, frío = 30 s sin el candidato, sin vaciar caché: no hay admin). 6 terminales bash+tmux, con el árbol listándose en un hilo de fondo. p50 / p95 en ms.

- (i) **ventana externa**: `startup.ps1`, ventana visible de nivel superior que responde, desde `CreateProcess`.
- (ii) **primer frame UI**: fin del primer `paint` de la UI (rejilla de 6 terminales, aún vacíos), desde `main()` + `cp→main`. Es la cifra comparable con NFR-1.
- (iii) **primer byte de la PTY** (terminal 0), (iv) **primer contenido útil** (primer frame con un carácter no vacío en el terminal 0: la barra de estado de tmux o el prompt).

**Sesiones nuevas** (tmux y helper muertos antes de cada arranque; es lo que medía la tabla anterior):

| Ruta | (i) ventana ext. | (ii) primer frame UI | (iii) primer byte PTY | (iv) primer contenido útil |
|---|---|---|---|---|
| GPUI a (ConPTY) | 313 / 464 | **448 / 462** | 346 / 355 | 1049 / 1185 |
| GPUI b (helper) | 320 / 338 | **320 / 342** | 328 / 378 | 757 / 847 |
| Frío (1 muestra) a / b | 494 / 343 | 470 / 314 | 357 / 323 | 1100 / 719 |
| Tauri a (dato previo) | 136 / 206 (templado) | 838 / 1098 (internos, sin `cp→main`) | — | listo: 4541 / 6526 (incl. árbol) |

**Sesiones tmux ya existentes** (el servidor tmux sigue vivo entre arranques, como al reabrir la app: `new -A` reengancha):

| Ruta | (i) ventana ext. | (ii) primer frame UI | (iii) primer byte PTY | (iv) primer contenido útil |
|---|---|---|---|---|
| GPUI a | 363 / 513 | 532 / 590 | 411 / 470 | 532 / 590 |
| GPUI b | 385 / 464 | 390 / 470 | 393 / 473 | 405 / 488 |

Lectura:
- **El primer frame UI de GPUI ya no está en 1,1–1,4 s: está en 320–530 ms.** Casi todo el tiempo que se atribuía a "arrancar" era WSL+tmux+bash (iv: ≈ 0,45–0,6 s tras el primer frame, 0,75–1,05 s desde CreateProcess). La cifra de NFR-1 de GPUI (ruta b: 320 / 342 ms) es **marginal** (300–500 ms), no "Pasa" por ≈ 20–40 ms, y **supera con holgura a Tauri** (≈ 840 ms internos; 136 ms de ventana vacía, pero sin UI útil).
- Ya desde `main()` hasta que GPUI/DirectX empiezan a renderizar pasan ≈ 290–340 ms (`first_render_start`), antes de cualquier trabajo del terminal. Es coste del framework/entorno, no de WSL. La ventana "responde" externamente a la vez (313–385 ms) o antes del primer frame pintado.
- La ruta a paga ≈ 100–130 ms más hasta el primer frame (448 vs 320 fresca; 532 vs 390 templada): `ConPTY` crea las 6 sesiones de forma síncrona en el hilo de UI antes de abrir la ventana. Es una hipótesis razonable (no probada aislando el hilo) y es arreglable en un producto real creando las PTY en segundo plano. La ruta b abre la ventana a la vez que el primer byte.
- El primer byte de la PTY llega antes o junto al primer frame (≈ 330–410 ms): wsl.exe arranca en paralelo; el tiempo hasta el contenido útil (iv) lo domina tmux+bash en WSL (≈ 0,4–0,7 s con sesión nueva) y desaparece al reenganchar sesiones vivas.
- El árbol de archivos (UNC, hilo de fondo) tarda 2,4–3,8 s y no bloquea el primer frame.
- Con `claude` en vez de bash (medición previa, sin separar columnas): 2,7 s p50 hasta primer contenido; sin repetir.

### Árbol de archivos (21 042 entradas, `.gitignore` respetado; medido 2026-11-18)

Fixture `spike/fixtures/big` (ext4 de WSL, 1056 directorios), mismo `ignore::WalkBuilder` (ocultos incluidos, `.git` excluido, orden por nombre) en los tres casos. n = 10 (más 1 primera petición aparte), caché de ficheros de Linux **caliente** (no hay root para vaciarla), p50 / p95 en ms:

| Vía | p50 / p95 |
|---|---|
| Hilo de GPUI por `\\wsl.localhost` (9P), medición previa | **3999 / 4708** (ruta a), 4272 / 5763 (ruta b) |
| Tauri por `\\wsl.localhost`, medición previa | ≈ 3400 |
| **Helper, listado puro dentro de WSL** (`agm-helper --list`, sin transporte) | **19,8 / 21,2** |
| **Helper por el protocolo**, petición en GPUI ruta b (`wsl.exe` + pipes) hasta el último lote decodificado (`--bench treehelper`) | **19,4 / 20,7** (primera petición del proceso: 21,7; primer lote a los 4,4 ms) |

- **El listado vía helper es ≈ 200× más rápido que por `\\wsl.localhost` (≈ 20 ms frente a ≈ 4 s)** y el transporte no cuesta nada medible: el tiempo total en el cliente (19,4) es igual al del walk que mide el helper (19,9 ms; el cliente sale incluso 0,5 ms por debajo, es decir, dentro del desfase entre los relojes de la VM de WSL y de Windows, ≈ 2-3 %). Los 21 042 entradas se reciben en 6 lotes de ≈ 4000 y el primer lote llega a los 4,4 ms, así que la UI puede pintar el árbol en streaming.
- Cifra a leer con cautela: es con caché caliente; con caché fría el walk dentro de WSL costará más (no medido), pero la vía 9P lleva el mismo coste *además* de su sobrecarga por llamada.
- **Cambios con inotify** (`Watch`, recursivo sobre el fixture; el watch tarda 39 ms en registrarse sobre 1056 directorios): latencia desde crear un fichero hasta el evento `Create` **en el cliente de GPUI = 0,66 / 0,90 ms** (n = 10, 0 pérdidas; el fichero se crea desde Windows por `\\wsl.localhost`, así que incluye la escritura 9P y el viaje del evento por los pipes), y **0,11 / 0,39 ms** dentro del propio proceso (`--watch-test`, solo inotify). Latencia de cambios sin sorpresas; el coste real a vigilar es el número de watches (ver PROTOCOL.md: `notify` recursivo también suscribe los directorios ignorados; un producto debería suscribir solo los que lista `ignore`).
- Archivos: `helper-tree-pure.json`, `helper-inotify-inprocess.json`, `gpui-b-tree-helper.json`, `gpui-b-tree-watch-helper.json`. Protocolo: `spike/helper/PROTOCOL.md`.

### Throughput (GPUI a/b frente a Tauri; medido 2026-11-18)

Mismo criterio que Tauri: tiempo total = desde escribir el comando hasta que el centinela (`__DONE__`) está parseado y pintado; fps = frames presentados durante la tarea / tiempo total (en GPUI = `paint` del terminal 0; en Tauri = rAF); p99 = percentil 99 del intervalo entre frames **dentro de cada repetición**, y la tabla da la mediana de esos p99 entre repeticiones. MiB/s = bytes que llegan al terminal (ya con `\r\n`) / 2^20 / tiempo. `cat` de un fichero base64 de 100 MiB (`/tmp/agm100m.txt` en GPUI, `/tmp/agm-100mb.txt` en Tauri, mismo tamaño) y `seq 1 5000000` (≈ 42 MiB). 1 terminal activo. p50 / p95 del tiempo total en s.

| Caso | n | GPUI a (ConPTY) | GPUI b (helper) | Tauri a (ConPTY) |
|---|---|---|---|---|
| `cat` 100 MB sin tmux | 10 | 1,94 / 2,28 s · 52 MiB/s · 170 fps · p99 17,6 ms | **1,24 / 1,43 s** · 82 MiB/s · 169 fps · p99 10,0 ms | 5,17 / 6,09 s · 19,7 MiB/s · 120 fps · p99 8,5 ms |
| `cat` 100 MB con tmux | 5 (Tauri 9) | 6,43 / 6,81 s · 16 MiB/s · 149 fps · p99 10,6 ms | 6,43 / 6,59 s · 16 MiB/s · 173 fps · p99 7,8 ms | 20,97 / 22,45 s · ≈ 5 MiB/s · sin datos de fps/p99 (abortó en la rep. 10) |
| `seq` sin tmux | 10 (Tauri 9) | 1,73 / 1,92 s · 24 MiB/s · 173 fps · p99 7,5 ms | **1,48 / 1,55 s** · 28 MiB/s · 169 fps · p99 9,8 ms | 2,63 / 2,82 s · 15,9 MiB/s · 90 fps · p99 33,1 ms |
| `seq` con tmux | 5 | 3,23 / 3,36 s · 2,0 MiB/s · 150 fps · p99 9,9 ms | 3,12 / 3,22 s · 2,0 MiB/s · 170 fps · p99 8,3 ms | 3,40 / 3,51 s · 1,9 MiB/s · 120 fps · p99 8,7 ms |

Notas de método:
- Con tmux se usó n = 5 en GPUI y en el `seq` de Tauri (con tmux `cat` tarda 6–21 s por repetición). El `cat` de Tauri con tmux son los 9 datos previos.
- Tauri `seq` sin tmux: el proceso con `--reps 10` se colgaba de forma intermitente (timeout de 240 s en la rep. 0 o 1; causa no investigada, no se corrigió el harness). Se midió con procesos independientes de 1 repetición; terminaron 9 de 12 intentos (los demás, descartados por no terminar en 40 s). n = 9.
- Con tmux llegan al terminal solo ≈ 6,7 MB de `seq` (≈ 42 MB sin tmux): tmux fusiona el repintado y descarta pantallas intermedias; por eso el `seq` con tmux no mide la app (los 3 casos ≈ 3,1–3,4 s). El tiempo viene de tmux.
- Los fps de GPUI (≈ 150–173) están cerca de la tasa del monitor (≈ 165 Hz); los de Tauri (120) parecen limitados por WebView2/rAF.

Lectura:
- **GPUI es 2,7–4,2× más rápido que Tauri en `cat` sin tmux, 3,3× con tmux, y 1,5–1,8× en `seq` sin tmux.** En `seq` con tmux empatan: manda tmux.
- **tmux cuesta ×3,3 (ruta a) a ×5,2 (ruta b) en `cat` masivo** incluso con GPUI (1,24–1,94 s → 6,4 s); el suelo con tmux es ≈ 6,4 s por 100 MB, igual en las dos rutas. Con Tauri se sumaban además ≈ 14 s de IPC/xterm. La conclusión previa "tmux multiplica por ~4" se matiza: es ≈ 3–5× según app y ruta, y gran parte del 4× de Tauri era la propia app.
- **La ruta b es ≈ 36 % más rápida en `cat` sin tmux (1,24 vs 1,94 s) y ≈ 15 % en `seq`**, porque evita ConPTY/conhost en el camino de datos; con tmux la ventaja desaparece (tmux es el cuello de botella).
- NFR-5 (≥ 60 fps y p99 de frame < 16,7 ms): fps pasa de sobra en todo; el p99 por repetición (mediana) pasa en todos salvo `cat` sin tmux en la ruta a (17,6 ms: marginal por ≈ 1 ms; el p95 de los p99 de la ruta b sin tmux también roza 18,6 ms). Tauri `seq` sin tmux falla el p99 (33 ms, 75 ms en p95). Falta comparar con Windows Terminal y comprobar artefactos visualmente.

### RAM con `claude` (medido 2026-11-18)

`ram.ps1`: suma de **Private Working Set** del árbol de procesos de la app (con `-Exe`; incluye `wsl.exe`, `conhost`, `OpenConsole`, `wslhost` y, en Tauri, los `msedgewebview2` propios), mediana de 5 instantáneas tras 60 s de reposo; **3 repeticiones por caso** (app lanzada de cero, tmux y helper muertos antes de cada una) y la tabla da la mediana de las 3. Terminales: N sesiones tmux con `claude` real (no bash). Windows Terminal: `wt.ps1 -Scenario ram` (ventana maximizada, N paneles con `wsl.exe` → tmux → `claude`). Cada celda: MB (rango de las 3 repeticiones).

| Candidato | 6 terminales | 10 terminales | Procesos (10 term.) | NFR-4 (10 term.: < 150 MB, ≤ 250) |
|---|---|---|---|---|
| GPUI a (ConPTY) | **64,9** (64,7–169,9) | **93,8** (93,8–93,8) | 51 | **Pasa** |
| GPUI b (helper) | **28,5** (28,1–28,6) | **29,4** (29,3–29,4) | 6 | Pasa (con la salvedad de abajo) |
| Tauri a (ConPTY) | **141,3** (139,2–142,4) | **180,6** (173,9–180,9) | 57 | **Marginal** (150–250) |
| Windows Terminal (control) | 57,6 (57,4–57,7) | 83,5 (83,0–83,6) | 26 | (referencia) |

Working Set (suma que cuenta páginas compartidas varias veces; **no** es la cifra del NFR): GPUI a 417 / 653 MB, GPUI b 119 / 120, Tauri 755 / 1011, WT 290 / 419 (6 / 10 terminales).

Notas de método y lectura:
- **GPUI ruta a**: la repetición 1 con 6 terminales dio 169,9 MB (WS 683 MB, 32 procesos) frente a 64,7 y 64,9 en las otras dos; es un valor atípico (no reproducido, causa no identificada, quizá procesos `wsl.exe`/`conhost` aún sin asentarse tras un arranque en frío del sistema); la mediana lo descarta, pero se conserva en el JSON.
- **GPUI ruta b no es comparable "uno a uno" con el resto**: en la ruta b el árbol de Windows son solo la app y 2 `wsl.exe` (6 procesos); las PTY las posee `agm-helper` **dentro de WSL** (en la VM), y eso no entra en el Private WS de Windows. Cuesta algo de RAM Linux (helper + tmux + `claude`, esto último común a todos) que aquí no se ve. Para comparar justamente falta medir el RSS del helper en WSL (no hecho; es un binario Rust pequeño, previsiblemente unos pocos MB). Con ConPTY (ruta a, Tauri, WT) cada panel arrastra su `wsl.exe` + `conhost` + `OpenConsole` + `wslhost` (≈ 5 procesos, ≈ 7 MB de Private WS por panel), y eso es la mayor parte del Private WS de GPUI a (la propia `spike-gpui.exe` pesa ≈ 19 MB).
- Tauri se queda en la banda marginal por los `msedgewebview2` (el 10 terminales ya son 57 procesos); Windows Terminal, con 10 paneles, también ronda los 84 MB, así que un terminal "normal" ya cuesta más de la mitad del presupuesto de NFR-4.
- `vmmem`/`vmmemWSL` (VM de WSL) quedó entre 5,9 y 9,7 GB en todas las mediciones, pero **no es utilizable para comparar candidatos**: contiene también las sesiones Claude Code del propio usuario, el agente que ejecuta este spike y la caché de archivos. Se reporta en los JSON (`vmmem_mb`) solo como dato.
- Primer intento invalidado: el primer lote se lanzó con `powershell -File ... -ArgList a,b,c`, que **pasa la lista como una sola cadena**; la app arrancó con valores por defecto (6 terminales con `bash`, ruta a) y por eso salían cifras idénticas (60 MB) en ruta a y b. Se descartó y se repitió llamando a los scripts con `-Command` (las listas entran como array). Los resultados de arriba son del lote bueno (comprobado: la ruta b ya muestra 6 procesos, y `claude` corriendo en las sesiones).

### CPU en reposo (medido 2026-11-18)

`idle.ps1`: 5 min tras 30 s de asentamiento (60 s en WT), 6 sesiones tmux con `claude` sin tocar. Tiempo de CPU kernel + usuario (`GetProcessTimes`) de todo el árbol, 1 muestra/s. **1 repetición por candidato** (5 min cada una; no se repitió por tiempo). "% de un núcleo" = 100 % es un núcleo lógico entero; "% del sistema" = sobre los 20 núcleos lógicos. p95 = percentil 95 de las ventanas de 10 s (30 por medición).

| Candidato | % de un núcleo (media) | p95 de ventanas de 10 s | % del sistema | NFR-6 (< 1 %, ≤ 3) |
|---|---|---|---|---|
| GPUI a (ConPTY) | **0,75** | 1,50 | 0,038 | **Pasa**, pero al borde |
| GPUI b (helper) | **0,90** | 1,98 | 0,045 | **Pasa**, pero al borde |
| Tauri a (ConPTY) | **0,23** | 0,61 | 0,011 | Pasa |
| Windows Terminal (control) | 0,04 | 0,09 | 0,002 | (referencia) |

- El NFR-6 es ambiguo respecto a la base del porcentaje (brief: "< 1 %"). Como % **del sistema** todos pasan por dos órdenes de magnitud (< 0,05 %); como % de **un núcleo** GPUI queda a 0,75–0,90 %, es decir, pasa de poco y con ventanas de 10 s que superan el 1 % (p95 1,5–2,0 %).
- GPUI gasta ≈ 3–4× más CPU que Tauri y ≈ 20× más que WT en reposo. **Causa (verificada 2026-11-18)**: la hipótesis del repintado era falsa. Con contadores en el prototipo (`AGM_STATS=1`: lecturas de PTY, bytes y paints por terminal) en 60 s de reposo con 6 `claude`: **0 lecturas, 0 bytes y 0 paints** (la UI solo repinta cuando llega algo: `poke` → `notify`). Aun así `spike-gpui.exe` gasta 0,70 % de un núcleo (`idle-breakdown.ps1`: es el único proceso del árbol que consume; `wsl.exe`, `conhost` y `wslhost` = 0,000 %), y con **1 terminal `bash`, sin árbol y sin tmux** sigue en ≈ 0,5–1,0 % (3 mediciones de 30 s con contadores por hilo, resolución 15,6 ms: 0,47 / 0,94 / 0,99 %): es un suelo del framework, no del terminal. El código de `gpui-pre-windows` 0.3.12 (`platform.rs`, `begin_vsync_thread`; `vsync.rs`) lanza un hilo `VSyncProvider` que, mientras la ventana es visible, hace `DwmFlush()` y `RedrawWindow(RDW_INVALIDATE)` sobre cada ventana **a cada vsync (≈ 165 Hz en este monitor)**; el hilo de UI despierta con cada `WM_PAINT` aunque no haya nada que dibujar. Son dos hilos que despiertan ≈ 165 veces por segundo (los únicos con CPU a nivel de hilo en el reposo: del orden de 0,15 y 0,3 % de un núcleo). El código de vsync no se ha modificado ni medido sin el bucle: la causa es inferida de los contadores a cero y del código del crate, no probada quitándolo. **No se aplicó arreglo**: no es código nuestro (habría que vendorizar y parchear el crate de plataforma de GPUI para no invalidar cuando no hay frame pedido, y no encontré en ese crate un gancho que diga "hay frame pendiente" para condicionar la invalidación), así que no es un cambio pequeño; el resultado de `idle.ps1` no cambia (0,75 % a / 0,90 % b). Es un coste fijo ≈ 0,7–0,9 % de un núcleo por ventana GPUI en Windows, independiente del número de terminales, y es lo que habría que arreglar upstream o con un parche si el NFR-6 se midiera en % de un núcleo con margen. Tauri/WebView2 y Windows Terminal no tienen ese bucle.
- No se midió GPU ni *wakeups* (PresentMon/xperf no instalados). La CPU de `vmmemWSL` salió 0 en los JSON: el contador (`TotalProcessorTime`) no es legible para ese proceso desde esta sesión, así que **no es una medida válida** de lo que consume WSL.
- **Corrección de `idle.ps1`** (obligada): la primera ejecución dio 0,000 % en los 4 candidatos, imposible (el árbol tiene 6–37 procesos y la propia `spike-gpui.exe` acumulaba CPU). La función `Sample-Cpu` devolvía siempre 0 con árboles de varios procesos (cálculo `[math]::Max(0, $c - $cpu[[int]$p.ProcessId])`; no se llegó a aislar exactamente por qué, ya que con un solo proceso funcionaba). Se reescribió con variables explícitas y se comprobó en un proceso de prueba (98 % con un bucle ocupado) y con los candidatos. Las cifras de arriba son de la versión corregida; los JSON con 0 se descartaron.

### Restauración, NFR-7 (10 terminales `claude`; medido 2026-11-18)

Método: se crean 10 sesiones tmux (`-L agm`) con `claude` real lanzando la app con `--terminals 10 --cmd claude` 25 s y cerrándola (las sesiones sobreviven en el servidor tmux, comprobado: `list-sessions` = 10 antes y después); luego `startup.ps1` lanza la app **10 veces + 1 "fría"** (frío = solo 5 s sin el candidato aquí, sin vaciar caché) **sin matar tmux**, de modo que `new -A` **reengancha** las 10 sesiones vivas. Para poder medirlo se amplió el escenario `startup` de `spike-gpui` (`bench.rs`): además del terminal 0, espera a que **las 10 terminales** tengan contenido y reporta el instante del **último** (`all_content_from_cp_ms`, desde `CreateProcess`). "Contenido" = primer frame que contiene algún carácter no vacío en esa terminal (aquí, la pantalla de `claude` repintada por tmux al reenganchar). p50 / p95 en ms:

| Ruta | Ventana externa (i) | Primer frame UI | **Último de 10 terminales con contenido (NFR-7)** | Externo (JSON escrito) |
|---|---|---|---|---|
| GPUI a (ConPTY) | 314,9 / 561 | 549 / 575 | **676 / 696 ms** | 695 / 717 |
| GPUI b (helper) | 312,2 / 333 | 291 / 315 | **333 / 358 ms** | 344 / 368 |

- **NFR-7 (< 2 s): pasa con holgura en las dos rutas** (0,68 s y 0,33 s). La ruta b reenganchando 10 sesiones tarda lo mismo que con 6 (≈ 0,34 s); la ruta a paga ≈ 0,12 s más por las 10 `ConPTY` creadas de forma síncrona.
- Límites: "prompt visible" se aproxima como "primer carácter no vacío"; tras reenganchar, tmux repinta la pantalla guardada de `claude`, así que con sesiones vivas coincide con el contenido real, pero no se mide el prompt interactivo como tal. No cubre la restauración con **sesiones muertas** (arranque en frío de 10 `claude`, ≈ 2,7 s solo para el primero con 6 terminales, medición previa) ni la persistencia entre reinicios de la máquina. No se comparó con Tauri (no está implementado en su bench).

### Línea base de Windows Terminal (medido 2026-11-18)

`wt.ps1` (ventana nueva con nombre, solo se cierra el `WindowsTerminal.exe` lanzado por el script).

**Arranque** (1 panel con `wsl.exe` + bash, sin tmux; `wt.exe` → ventana visible que responde, y "listo" = el shell dentro del panel escribe un marcador; 1 frío + 10 templados, p50 / p95 ms):

| Candidato | Ventana externa | Primer dato del shell |
|---|---|---|
| Windows Terminal | **478 / 506** (frío 582) | 448 / 483 (frío 541) |
| GPUI a / b (sesiones nuevas, 6 term., ver Arranque) | 313 / 464, 320 / 338 | 346 / 355, 328 / 378 (primer byte) |
| Tauri a | 136 / 206 (ventana vacía) | 838 / 1098 (primer frame, interno) |

WT no es más rápido que GPUI en arranque: cuesta ≈ 480 ms hasta una ventana útil, más que la ruta b de GPUI (≈ 320 ms) y por encima del NFR-1 (< 300 ms, ≤ 500) en el límite marginal. Es una referencia razonable de lo que el usuario acepta hoy. (Los dos métodos no son idénticos: WT es 1 panel y mide el marcador del shell; las apps GPUI abren 6 terminales.)

**Throughput** (mismo guion del banco: `cat` de 100 MiB y `seq 1 5000000` con `date +%s%N` dentro de bash, n = 10; tiempo total, p50 / p95; WT no expone fps ni p99 de frame; fichero de `cat` = texto repetido de `yes`, distinto del base64 aleatorio de GPUI y del de Tauri, mismo tamaño):

| Caso | Windows Terminal | GPUI a | GPUI b | Tauri a |
|---|---|---|---|---|
| `cat` 100 MB sin tmux | 1,64 / 1,68 s (≈ 61 MiB/s) | 1,94 / 2,28 | **1,24 / 1,43** | 5,17 / 6,09 |
| `cat` 100 MB con tmux | 7,53 / 7,87 s | 6,43 / 6,81 | 6,43 / 6,59 | 20,97 / 22,45 |
| `seq` sin tmux | 1,63 / 1,70 s | 1,73 / 1,92 | **1,48 / 1,55** | 2,63 / 2,82 |
| `seq` con tmux | 3,15 / 3,32 s | 3,23 / 3,36 | 3,12 / 3,22 | 3,40 / 3,51 |

- Sin tmux, **GPUI b es ≈ 25 % más rápido que WT** en `cat` y ≈ 9 % en `seq`; GPUI a es ≈ 18 % más lento en `cat` y ≈ 6 % en `seq`; **Tauri es ≈ 3,1× más lento que WT en `cat`** y ≈ 1,6× en `seq`. Con tmux, el suelo (≈ 6,4 s por 100 MB) lo pone tmux y GPUI queda ≈ 15 % por debajo de WT (WT 7,5 s). NFR-5 "MB/s frente a Windows Terminal": GPUI a/b están en paridad o mejor, Tauri no.

### Checklist del TUI de Claude (GPUI, autotest automático por inyección + verificación visual; 2026-11-18)

**Autotest** (`--bench selftest`, bash, con y sin tmux, rutas a y b): color verdadero, ratón SGR, bracketed paste, focus events, Shift+Enter → `ESC CR`, Backspace → DEL, UTF-8 de doble ancho, DEC 2026 y pantalla alternativa: **✅ las 10 comprobaciones en las 4 combinaciones**.

**Pantalla alternativa con tmux: no era un fallo real, era un falso negativo del autotest.** Comprobado con `less` (que usa `ESC[?1049h`) vía `altscreen.ps1`:

| | ALT_SCREEN al inicio | durante `less` | tras `q` | contenido |
|---|---|---|---|---|
| sin tmux | false | true | false | correcto: `less` oculta `MAIN_MARK`, `q` lo restaura |
| con tmux | **true** (siempre) | true | **true** | correcto: igual que sin tmux |

tmux entra en la pantalla alternativa de la terminal externa al engancharse y deja ese estado fijo; el alt-screen interno de `less` lo gestiona él redibujando el panel dentro de la terminal externa. El autotest exigía que el *flag* `ALT_SCREEN` volviera a `false`, cosa que con tmux no ocurre nunca. El contenido sí es el correcto. Se corrigió el autotest (con tmux solo se exige el contenido; el flag se guarda aparte como `alt_screen_mode_flag_toggles`) y las 4 combinaciones pasan. **Conclusión: la pantalla alternativa funciona con y sin tmux.**

**Verificación visual de `claude`** (`visual.ps1`; capturas con `shot.ps1`, vistas a ojo; 1 terminal `claude`, cwd del repo, 1 prompt corto por app, más un segundo prompt de 80 líneas en ruta b y Tauri). Muestras en `docs/spike-capturas/` (9 PNG; el resto en `C:\Users\angel\dev\shots`):

| Momento | GPUI a | GPUI b | Tauri |
|---|---|---|---|
| Arranque de `claude` (logo, aviso, caja de entrada, barra) | ✅ | ✅ | ✅ |
| Durante respuesta en streaming (spinner "Manifesting…", edición con diff en verde) | ✅ capturado en el spinner | solo capturada la respuesta ya terminada (80 líneas en < 1 s) | solo respuesta terminada (≈ 2 s) |
| Tras redimensionar (1100×650 y 1700×1000) | ✅ reflujo correcto, sin restos | ✅ | ✅ (la barra de scroll del árbol aparece al encoger, es del árbol, no del terminal) |
| Abrir menú `/` y cerrarlo con Esc | ✅ menú con descripciones en 2 columnas; al cerrar no quedan restos | ✅ | ✅ |
| Doble ancho (`日本語`), emoji (😀) y `ñ` en la caja de entrada | ✅ cada ideograma ocupa 2 celdas y el cursor queda alineado tras `AB` | ✅ | ✅ |

Resultado: **ningún resto, celda corrupta, parpadeo visible ni desalineación de caracteres dobles** en ninguna de las tres combinaciones. Detalles menores: el emoji sale con un hueco algo mayor que 2 celdas a su izquierda en GPUI (glifo de color más estrecho que la celda; no desalinea el cursor); el cursor de bloque tapa la primera letra del texto de ayuda gris de la caja (comportamiento esperado de `claude`). Los parpadeos son sensibles al tiempo y las capturas estáticas no los detectan por completo: queda como comprobación manual ver una respuesta larga en directo (abajo).

**Cierre sin procesos colgados**: cerrada la ventana con `CloseMainWindow` (como el usuario) tras la sesión, a los 5 s no queda ningún `spike-gpui`, `spike-tauri`, `OpenConsole`, `msedgewebview2` propio, `wsl.exe` ni `agm-helper` (en WSL: `pgrep` vacío) en ninguna de las tres combinaciones. Un `conhost` aparecía en el recuento a los 5 s en la ruta b y ya no existía poco después (es el del propio PowerShell o uno que tarda en morir; no queda). Las sesiones **tmux sobreviven al cierre a propósito** (es la persistencia de NFR-7; no cuentan como cuelgue).

**Verificación manual pendiente del usuario**:
- **IME** (composición): **implementado el 2026-11-19** (`EntityInputHandler`: texto marcado subrayado en el cursor, enviado a la PTY solo al confirmar; la ventana del IME se ancla a la celda del cursor), pero **no probado** con un IME real (la inyección por `SendInput` no genera `WM_IME_COMPOSITION`). Probar activando el IME de Microsoft Japonés/Pinyin, escribir `nihon` y ver si aparece el texto subrayado junto al cursor y si al confirmar entra `日本` en la caja de `claude`.
- **Teclas muertas del teclado español** (`´`+`a` → `á`, `~`+`n` → `ñ`): **verificadas por inyección en GPUI (ver "Arreglo de teclas muertas" abajo)**; falta repetirlas a mano en la caja de `claude` (GPUI y Tauri).
- **Parpadeo en vivo**: dejar una respuesta larga en streaming (p. ej. "cuenta del 1 al 300") con la ventana a pantalla completa y mirar si hay parpadeo o saltos; hacer lo mismo arrastrando el borde de la ventana. Las capturas no cubren esto.

## 3. Pendiente para reanudar

1. ~~Unificar los puntos t1/t2 de latencia entre GPUI y Tauri y repetir las dos.~~ **Hecho (2026-11-18)**: t1 en el `read()` de Rust, t2r/t2p; ver §2. Incluye la ruta b de GPUI en bash.
2. ~~GPUI: separar el arranque de la ventana del arranque de WSL; throughput (`cat`, `seq`) en las rutas a y b.~~ **Hecho (2026-11-18)**: arranque en cuatro marcas y throughput a/b frente a Tauri (completado `seq` de Tauri); además la latencia a/b en `claude` con n = 600: la ventaja de b es ruido. Ver §2.
3. ~~RAM (6 y 10 terminales con `claude`) e idle 5 min con `bench/ram.ps1` e `idle.ps1` para GPUI, Tauri y Windows Terminal.~~ **Hecho (2026-11-18)**: RAM con 3 repeticiones por caso (mediana), idle 5 min (1 repetición), y NFR-7 con 10 terminales reenganchando sesiones vivas (GPUI a y b); ver §2. Se corrigieron `idle.ps1` y `wt.ps1` (y se amplió el escenario `startup` de `spike-gpui`).
4. ~~Línea base de Windows Terminal (startup, RAM, throughput).~~ **Hecho (2026-11-18)**: arranque, RAM (6/10), idle y throughput de WT; ver §2.
5. ~~Árbol de archivos vía helper (inotify/`ignore` dentro de WSL).~~ **Hecho (2026-11-18)**: `ListTree` y `Watch` en el helper; árbol completo en 19,4 ms p50 frente a ≈ 4 s por `\\wsl.localhost`, evento inotify en 0,66 ms; ver §2.
6. ~~Verificación visual de `claude` (restos/parpadeo) en las dos apps; investigar alt-screen con tmux.~~ **Hecho (2026-11-18)**: sin defectos visibles en GPUI a/b ni Tauri; el alt-screen con tmux era un falso negativo del autotest; cierre limpio. Pendiente solo lo manual (IME, teclas muertas, parpadeo en vivo); ver §2.
7. ~~Arreglar `spike/bench/run-tauri.ps1`~~ **Hecho**: no tenía error de sintaxis (verificado con el parser de PowerShell) y se ejecutó entero para la latencia. **NOTAS.md de gpui y tauri escritas (2026-11-18).**
8. ~~Informe final y decisión con las reglas del brief §5.~~ **Hecho (2026-11-18)**: ver `docs/spike-decision.md` (stack GPUI; ConPTY+tmux en el MVP, helper para árbol/eventos).

## 4. Lectura provisional (no es la decisión)

- GPUI cumple el punto de control, el checklist automático y la verificación visual de `claude` (sin restos ni corrupción; alt-screen con tmux OK); su render (≈ 3,5 ms) está bajo los 10 ms internos. Las teclas muertas se arreglaron el 2026-11-19 (ver abajo); el IME CJK está implementado pero sin probar con un IME real.
- Lo que domina la latencia dentro de `claude` es el tramo PTY/WSL (≈ 5 ms p50 y 6–9 ms p95 hasta que el `read()` ve el eco), no la UI; ambas apps empatan ahí. Esto apoya la hipótesis del brief.
- **La ruta b (ayudante) no mejora la latencia**: repetida con n = 600 por ruta en `claude`, a y b empatan (+2 % p50, −3 % p95, no significativo). Tampoco el arranque ni el throughput con tmux (el cuello es tmux). Sí ayuda en `cat` masivo sin tmux (−36 %) y a abrir la ventana ≈ 100 ms antes (ConPTY síncrono en el hilo de UI). Por el criterio del brief §5 (iii), el ayudante-dueño-de-PTYs queda en v2 por latencia; su caso queda en el árbol de archivos y en el throughput, no en la latencia. **El árbol lo confirma con fuerza: el helper lista 21 042 entradas en ≈ 20 ms frente a ≈ 4 s por `\\wsl.localhost` (≈ 200×) y avisa de cambios con inotify en < 1 ms.** Esto es independiente de la ruta de las PTY: un helper solo para fichero/watch (sin PTYs) ya compensa, y es útil para GPUI y para Tauri.
- **Arranque: GPUI queda marginal, no pasa**: primer frame de UI ≈ 320 ms (ruta b) a 450 ms (ruta a) desde `CreateProcess`, frente a < 300 ms de NFR-1; de ellos ≈ 290 ms son el arranque de GPUI/DirectX antes de renderizar. Tauri queda en ≈ 840 ms (falla). El resto del "arranque" anterior (1,1–1,4 s) era WSL+tmux+bash y no cuenta para NFR-1, aunque sí para la sensación de "sesión lista" (≈ 0,45–0,6 s tras el primer frame).
- Throughput: GPUI es 2,7–4× más rápido que Tauri y pasa NFR-5 en fps; `cat` sin tmux en la ruta a roza el límite de p99 (17,6 ms vs 16,7). La salida masiva con tmux (≈ 6,4 s por 100 MB, ×3–5) y la lectura del árbol por `\\wsl.localhost` (4 s) son los dos cuellos de botella claros, y ambos dependen de WSL, no de la app.
- **RAM (NFR-4, 10 terminales con `claude`)**: GPUI a 94 MB (**pasa**, < 150), GPUI b 29 MB (pasa, pero sin contar el helper dentro de WSL), Tauri 181 MB (**marginal**, 150–250); Windows Terminal, de control, 84 MB. Tauri ya no cumple el objetivo, GPUI sí, y el coste de GPUI a es casi todo `wsl.exe`/`conhost`/`OpenConsole` por panel, no la app.
- **CPU en reposo (NFR-6)**: pasa en los cuatro (GPUI 0,75–0,90 % de un núcleo; Tauri 0,23 %; WT 0,04 %; todos < 0,05 % del sistema), pero GPUI queda **a menos de 0,25 puntos del límite de 1 %** y es el peor de los cuatro. **Causa identificada: no es el terminal (0 paints en reposo) sino el hilo de vsync de `gpui-pre-windows`, que invalida la ventana a cada vsync (≈ 165 Hz) y despierta la UI; es un suelo fijo del framework (≈ 0,7–0,9 % de un núcleo por ventana, con 1 o 6 terminales)**. No se arregló en el spike (requiere parchear el crate de plataforma). Una sola repetición de `idle.ps1`; si pasa a decidir, repetirla y medir GPU/*wakeups*.
- **Restauración (NFR-7)**: pasa con mucha holgura (ruta a 0,68 s, ruta b 0,33 s con 10 terminales `claude` reenganchadas).
- **Windows Terminal como referencia**: arranque ≈ 480 ms, 84 MB con 10 paneles, 0,04 % de CPU, 1,6 s por 100 MB sin tmux. GPUI b lo supera en arranque (≈ 320 ms) y throughput sin tmux (-25 %), pero gasta ≈ 20× más CPU en reposo; Tauri queda por detrás en todo salvo CPU en reposo.
- Balance actualizado: con los NFR medidos hasta ahora **GPUI pasa NFR-4, 6 y 7 y queda marginal en NFR-1; Tauri falla NFR-1 y NFR-5 y es marginal en NFR-4**. La ruta b sigue sin justificarse por latencia; su ventaja (arranque y throughput sin tmux) y su coste (RAM Linux no medida) quedan por pesar en la decisión final (§3, punto 8).

## Arreglo de teclas muertas e IME en GPUI (2026-11-19)

**Causa**: Windows compone la tecla muerta y entrega el resultado por `WM_CHAR`; `gpui-pre-windows` (`handle_char_msg`) lo pasa a `InputHandler::replace_text_in_range`, y el prototipo no registraba ninguno (leía `key_char` en `on_key_down`). `key_char` de la tecla muerta es el acento suelto y el carácter compuesto no llegaba.

**Arreglo** (`spike/gpui/src/term.rs`): `TermView` implementa `EntityInputHandler` y se registra en cada paint del canvas (`window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)`). `replace_text_in_range` escribe en la PTY; `replace_and_mark_text_in_range` guarda el texto marcado (se dibuja subrayado en el cursor) y `unmark_text`/`replace_text_in_range` lo cierran, enviándolo solo al confirmar; `bounds_for_range` devuelve la celda del cursor. **Evitar doble entrada**: Windows genera `WM_CHAR` aunque `on_key_down` ya haya consumido la tecla, así que `on_key_down` ignora las teclas de texto (`key_char` sin modificadores, o Ctrl+Alt = AltGr) y atiende solo las demás: Enter, Shift+Enter → `ESC CR`, Backspace, Tab, flechas, Esc, Ctrl+letra, Alt+letra (`WM_SYSCHAR` no llega al handler), F-teclas. Caso especial: Ctrl+Espacio manda NUL por `on_key_down` y se descarta el `' '` de `WM_CHAR` que Windows genera igualmente. El bench sigue inyectando por `handle_keystroke` (ruta completa, incluye teclas de texto), de modo que su camino no cambió.

**Verificación** (`spike/gpui/ime-test.ps1 -Route a|b [-Tmux]`): lanza `spike-gpui.exe --terminals 1 --cmd bash`, activa en esa ventana el teclado español (`LoadKeyboardLayout("0000040A")` + `WM_INPUTLANGCHANGEREQUEST`; restaura la original al terminar), exige que sea la ventana en primer plano, teclea con Unicode `stty raw -echo; head -c N | od -An -tx1 -v > /tmp/gm-o.txt` y luego inyecta con `SendInput` y **scancodes** (pasan por `TranslateMessage`) las 18 teclas; compara los bytes recibidos por la PTY con los esperados. Resultado: **OK exacto en las 4 combinaciones** (a/b × sin/con tmux): `´a`→`c3 a1`, `´e`→`c3 a9`, tecla `ñ`→`c3 b1`, `¨u`→`c3 bc`, `^a`→`c3 a2`, `´`+espacio→`c2 b4`, `a b`→`61 62`, Backspace→`7f`, Shift+Enter→`1b 0d`, Enter→`0d`, Tab→`09`, Ctrl+C→`03`, Alt+a→`1b 61`, Up→`1b 5b 41`, Left→`1b 5b 44`, Esc→`1b`, espacio→`20`; ni duplicados ni pérdidas. Ctrl+Espacio→`00` solo llega en la ruta b: **ConPTY (ruta a) descarta el NUL** (no es del arreglo; en tmux/b sí llega). Autotest `--bench selftest` (bash, 4 combinaciones): igual que antes del cambio (10/10 sin tmux; con tmux `alt_screen_mode_flag_toggles` = false como en la corrida previa, el falso negativo conocido de tmux; las demás 9 OK).

**Latencia en `claude`, ruta a** (tmux, 6 terminales, n = 200, 0 timeouts; `bench.sh latency a` solo para `claude`): antes 13,85 / 18,79 ms (p50 / p95); después **13,35 / 16,67 ms**. No empeora (la diferencia está dentro del ruido entre corridas). Comparabilidad: el bench inyecta en `handle_keystroke`, que no pasa por `on_key_down` ni por `WM_CHAR`, así que **no mide** el camino nuevo (`replace_text_in_range` → `input_text`, que hace lo mismo: `scroll_bottom` + `write`); el coste añadido de ese camino es un `Mutex` de `preedit` y no se ha medido por separado.

**Límites**: probado con `bash` en modo crudo, no con la caja de `claude`; IME real sin probar; el subrayado del texto marcado no se ha visto; solo se probó la distribución 0000040A (España).

**Repetir a mano**:
```
spike/gpui/build.sh
wsl.exe -d Ubuntu -- tmux -L agm kill-server
powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'C:\Users\angel\dev\gm-spike\gpui\ime-test.ps1' -Route a            # o -Route b, y -Tmux
# a mano en claude con teclado Español (España):
C:\Users\angel\dev\gm-spike\gpui\target\release\spike-gpui.exe --route a --terminals 1 --cmd claude    # escribir ´a  ´e  ñ  ^a  ¨u
```
