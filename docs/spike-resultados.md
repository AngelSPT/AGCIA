# Resultados del spike de rendimiento — PARCIAL

> Estado: **pausado por el usuario el 2026-11-18** (≈ día 1 del timebox de 10 días).
> Datos brutos: `spike/bench/results/*.json`. Método y convenciones: `spike/README.md`.
> PC: Windows 11 build 26200, Core 9 270H, RTX 5070 Laptop, 32 GB; WSL2 Ubuntu 24.04, tmux 3.4, Claude Code 2.1.327.
> Todas las cifras: build release, p50 / p95 en ms, n = 10 (arranque, árbol) o 200 (latencia).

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
- Ruta a vs ruta b (GPUI): ya **no se ve diferencia** en bash (±0,3 ms) y en `claude` b gana 0,5 ms en p50 y 2,4 ms en p95 (13,3/16,4 vs 13,8/18,8). Con esta medición repetida, la ventaja de la ruta b que aparecía en la tabla anterior (−27 % p50, −55 % p95) **no se reproduce**: la mejora es < 5 % en p50 y ≈ 13 % en p95, lejos del criterio del brief. Ojo: la ejecución anterior pudo estar afectada por ruido de sistema; conviene repetir con n mayor antes de descartar la ruta b.
- Tanto GPUI como Tauri cumplen holgadamente el objetivo interno < 10 ms en bash; en `claude` ninguno (13–14 ms p50) por el tramo PTY.

### Arranque (desde `CreateProcess` hasta primer contenido del terminal 0)

| Caso | GPUI a | GPUI b | Tauri a |
|---|---|---|---|
| 6 terminales bash+tmux | 1380 / 1602 | 1134 / 1534 | listo: 4541 / 6526 (templado) |
| 1 terminal | 1106 / 1436 | 1158 (n = 1) | — |
| 6 terminales `claude` | 2712 / 5370 | 2699 / 6053 (n = 5) | — |
| Ventana visible / primer frame | no medido aparte | — | ventana 136 / 206; primer frame interno 838 / 1098 |

Estas cifras incluyen arrancar `wsl.exe` + tmux + bash: **no** miden el objetivo NFR-1 (< 300 ms hasta ventana útil). Falta separar "primer frame de la ventana" de "primer byte de WSL" en GPUI. Tauri ya muestra que su primer frame interno (≈ 840 ms) incumple NFR-1.

### Árbol de archivos (21 042 entradas, `.gitignore` respetado)

Leído desde Windows por `\\wsl.localhost` con el crate `ignore`: **4,0–4,3 s p50** (GPUI), 3,4 s (Tauri). Confirma que el listado debe hacerlo el ayudante dentro de WSL (no medido aún por esa vía).

### Throughput (Tauri; GPUI pendiente)

| Caso | Tiempo p50 / p95 | MB/s | fps | p99 frame |
|---|---|---|---|---|
| `cat` 100 MB sin tmux | 5,2 s / 6,1 s | 19,7 | 120 | 8,5 ms |
| `cat` 100 MB con tmux | 21,0 s / 22,5 s | ≈ 5 | — | — |

tmux multiplica por ~4 el tiempo de salida masiva. Es un dato relevante para la decisión tmux vs helper-dueño-de-PTYs.

### Checklist del TUI de Claude (GPUI, autotest automático por inyección)

Color verdadero, ratón SGR, bracketed paste, focus events, Shift+Enter → `ESC CR`, Backspace → DEL, UTF-8 de doble ancho y DEC 2026: ✅ en ambas rutas, con y sin tmux. Pantalla alternativa: ✅ sin tmux, ❌ con tmux (probablemente el autotest no ve el alt-screen interno porque tmux redibuja; **por verificar**, no concluir que sea un fallo). Sin verificar a ojo: restos/parpadeo de `claude`, IME, redimensionado y cierre sin cuelgues.

## 3. Pendiente para reanudar

1. ~~Unificar los puntos t1/t2 de latencia entre GPUI y Tauri y repetir las dos.~~ **Hecho (2026-11-18)**: t1 en el `read()` de Rust, t2r/t2p; ver §2. Incluye la ruta b de GPUI en bash.
2. GPUI: separar el arranque de la ventana del arranque de WSL; throughput (`cat`, `seq`) en las rutas a y b. (La latencia de la ruta b en bash ya está medida.)
3. RAM (6 y 10 terminales con `claude`) e idle 5 min con `bench/ram.ps1` e `idle.ps1` para GPUI, Tauri y Windows Terminal.
4. Línea base de Windows Terminal (startup, RAM, throughput).
5. Árbol de archivos vía helper (inotify/`ignore` dentro de WSL).
6. Verificación visual de `claude` (restos/parpadeo) en las dos apps; investigar alt-screen con tmux.
7. ~~Arreglar `spike/bench/run-tauri.ps1`~~ **Hecho**: no tenía error de sintaxis (verificado con el parser de PowerShell) y se ejecutó entero para la latencia. Pendiente: escribir `spike/gpui/NOTAS.md` y `spike/tauri/NOTAS.md`.
8. Informe final y decisión con las reglas del brief §5.

## 4. Lectura provisional (no es la decisión)

- GPUI cumple el punto de control y el checklist automático; su render (≈ 3,5 ms) está bajo los 10 ms internos.
- Lo que domina la latencia dentro de `claude` es el tramo PTY/WSL (≈ 5 ms p50 y 6–9 ms p95 hasta que el `read()` ve el eco), no la UI; ambas apps empatan ahí. Esto apoya la hipótesis del brief.
- Leer el árbol por `\\wsl.localhost` (4 s) y la salida masiva a través de tmux (×4) son los dos cuellos de botella claros, y ambos apuntan a dar más peso al ayudante dentro de WSL.
