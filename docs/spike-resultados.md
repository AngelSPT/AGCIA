# Resultados del spike de rendimiento — PARCIAL

> Estado: **pausado por el usuario el 2026-11-18** (≈ día 1 del timebox de 10 días); reanudado el mismo día para arranque, throughput y latencia a/b.
> Datos brutos: `spike/bench/results/*.json`. Método y convenciones: `spike/README.md`.
> PC: Windows 11 build 26200, Core 9 270H, RTX 5070 Laptop, 32 GB; WSL2 Ubuntu 24.04, tmux 3.4, Claude Code 2.1.327.
> Todas las cifras: build release, p50 / p95 en ms, n = 10 (arranque, árbol), 200 (latencia; 600 por ruta en `claude` a/b) o 5–10 (throughput, ver §2).

## 1. Qué está construido

| Pieza | Estado |
|---|---|
| `agm-helper` (Linux, PTYs nativas, protocolo binario por stdio; `spike/helper/PROTOCOL.md`) | Funciona; instalado en `~/.local/bin/agm-helper` |
| F1 `spike-gpui` (GPUI + alacritty_terminal, rutas a y b, árbol, 6 terminales) | Compila en Windows y renderiza `claude`. **Punto de control superado** |
| F2 `spike-tauri` (Tauri v2 + xterm.js WebGL, ruta a) | Compila y funciona; benchmarks parciales |
| `spike/bench/*.ps1` (startup, ram, idle, wt) | Escritos; **sin ejecutar** RAM/idle/WT. `run-tauri.ps1` funciona (latencia ejecutada) |
| `NOTAS.md` de gpui y tauri | **No escritas** |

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

### Árbol de archivos (21 042 entradas, `.gitignore` respetado)

Leído desde Windows por `\\wsl.localhost` con el crate `ignore`: **4,0–4,3 s p50** (GPUI), 3,4 s (Tauri). Confirma que el listado debe hacerlo el ayudante dentro de WSL (no medido aún por esa vía).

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

### Checklist del TUI de Claude (GPUI, autotest automático por inyección)

Color verdadero, ratón SGR, bracketed paste, focus events, Shift+Enter → `ESC CR`, Backspace → DEL, UTF-8 de doble ancho y DEC 2026: ✅ en ambas rutas, con y sin tmux. Pantalla alternativa: ✅ sin tmux, ❌ con tmux (probablemente el autotest no ve el alt-screen interno porque tmux redibuja; **por verificar**, no concluir que sea un fallo). Sin verificar a ojo: restos/parpadeo de `claude`, IME, redimensionado y cierre sin cuelgues.

## 3. Pendiente para reanudar

1. ~~Unificar los puntos t1/t2 de latencia entre GPUI y Tauri y repetir las dos.~~ **Hecho (2026-11-18)**: t1 en el `read()` de Rust, t2r/t2p; ver §2. Incluye la ruta b de GPUI en bash.
2. ~~GPUI: separar el arranque de la ventana del arranque de WSL; throughput (`cat`, `seq`) en las rutas a y b.~~ **Hecho (2026-11-18)**: arranque en cuatro marcas y throughput a/b frente a Tauri (completado `seq` de Tauri); además la latencia a/b en `claude` con n = 600: la ventaja de b es ruido. Ver §2.
3. RAM (6 y 10 terminales con `claude`) e idle 5 min con `bench/ram.ps1` e `idle.ps1` para GPUI, Tauri y Windows Terminal.
4. Línea base de Windows Terminal (startup, RAM, throughput).
5. Árbol de archivos vía helper (inotify/`ignore` dentro de WSL).
6. Verificación visual de `claude` (restos/parpadeo) en las dos apps; investigar alt-screen con tmux.
7. ~~Arreglar `spike/bench/run-tauri.ps1`~~ **Hecho**: no tenía error de sintaxis (verificado con el parser de PowerShell) y se ejecutó entero para la latencia. Pendiente: escribir `spike/gpui/NOTAS.md` y `spike/tauri/NOTAS.md`.
8. Informe final y decisión con las reglas del brief §5.

## 4. Lectura provisional (no es la decisión)

- GPUI cumple el punto de control y el checklist automático; su render (≈ 3,5 ms) está bajo los 10 ms internos.
- Lo que domina la latencia dentro de `claude` es el tramo PTY/WSL (≈ 5 ms p50 y 6–9 ms p95 hasta que el `read()` ve el eco), no la UI; ambas apps empatan ahí. Esto apoya la hipótesis del brief.
- **La ruta b (ayudante) no mejora la latencia**: repetida con n = 600 por ruta en `claude`, a y b empatan (+2 % p50, −3 % p95, no significativo). Tampoco el arranque ni el throughput con tmux (el cuello es tmux). Sí ayuda en `cat` masivo sin tmux (−36 %) y a abrir la ventana ≈ 100 ms antes (ConPTY síncrono en el hilo de UI). Por el criterio del brief §5 (iii), el ayudante-dueño-de-PTYs queda en v2 por latencia; su caso queda en el árbol de archivos (leer por `\\wsl.localhost` tarda 4 s) y en el throughput, no en la latencia.
- **Arranque: GPUI queda marginal, no pasa**: primer frame de UI ≈ 320 ms (ruta b) a 450 ms (ruta a) desde `CreateProcess`, frente a < 300 ms de NFR-1; de ellos ≈ 290 ms son el arranque de GPUI/DirectX antes de renderizar. Tauri queda en ≈ 840 ms (falla). El resto del "arranque" anterior (1,1–1,4 s) era WSL+tmux+bash y no cuenta para NFR-1, aunque sí para la sensación de "sesión lista" (≈ 0,45–0,6 s tras el primer frame).
- Throughput: GPUI es 2,7–4× más rápido que Tauri y pasa NFR-5 en fps; `cat` sin tmux en la ruta a roza el límite de p99 (17,6 ms vs 16,7). La salida masiva con tmux (≈ 6,4 s por 100 MB, ×3–5) y la lectura del árbol por `\\wsl.localhost` (4 s) son los dos cuellos de botella claros, y ambos dependen de WSL, no de la app.
