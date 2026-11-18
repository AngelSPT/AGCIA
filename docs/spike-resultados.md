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
| `spike/bench/*.ps1` (startup, ram, idle, wt) | Escritos; **sin ejecutar** RAM/idle/WT. `run-tauri.ps1` quedó a medio editar (posible error de sintaxis) |
| `NOTAS.md` de gpui y tauri | **No escritas** |

## 2. Resultados medidos

### Latencia interna (tecla inyectada en el manejador de la app → eco → frame)

| Candidato / ruta | bash sin tmux | bash + tmux | dentro de `claude` | desglose `claude` (PTY / render) |
|---|---|---|---|---|
| GPUI ruta a (ConPTY) | 3,9 / 6,6 | 4,0 / 6,6 | 15,6 / **54,3** | 11,2 / 3,8 |
| GPUI ruta b (helper) | — | — | **11,3 / 24,6** | 7,2 / 3,7 |
| Tauri ruta a (ConPTY) | 2,6 / 3,5 | 3,1 / 4,9 | 7,7 / 14,1 | 7,0 / 0,7 |

**No comparables todavía entre GPUI y Tauri**: GPUI para t1 cuando el eco ya está parseado en la rejilla y t2 al terminar de construir la escena; Tauri para t1 al llegar los bytes al frontend y t2 en el siguiente `requestAnimationFrame`. Hay que unificar los puntos de medida antes de concluir.

Sí es válido dentro de GPUI: **la ruta b (helper) reduce la latencia en `claude` un 27 % en p50 y un 55 % en p95**, y el ahorro está en el tramo PTY (11,2 → 7,2 ms), no en el render. Con criterios del brief: mejora < 30 % y < 10 ms en p50 ⇒ aún **no** "gana claramente"; el p95 sí apunta a ello. Pendiente: render de `claude` sin repintado forzado por ambas rutas.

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

1. Unificar los puntos t1/t2 de latencia entre GPUI y Tauri y repetir las dos.
2. GPUI: separar el arranque de la ventana del arranque de WSL; throughput (`cat`, `seq`) en las rutas a y b; latencia de la ruta b en bash.
3. RAM (6 y 10 terminales con `claude`) e idle 5 min con `bench/ram.ps1` e `idle.ps1` para GPUI, Tauri y Windows Terminal.
4. Línea base de Windows Terminal (startup, RAM, throughput).
5. Árbol de archivos vía helper (inotify/`ignore` dentro de WSL).
6. Verificación visual de `claude` (restos/parpadeo) en las dos apps; investigar alt-screen con tmux.
7. Arreglar `spike/bench/run-tauri.ps1` si quedó roto; escribir `spike/gpui/NOTAS.md` y `spike/tauri/NOTAS.md`.
8. Informe final y decisión con las reglas del brief §5.

## 4. Lectura provisional (no es la decisión)

- GPUI cumple el punto de control y el checklist automático; su render (≈ 3,5 ms) está bajo los 10 ms internos.
- Lo que domina la latencia dentro de `claude` es el tramo PTY/WSL (7–11 ms p50, colas de 50 ms con ConPTY), no la UI. Esto apoya la hipótesis del brief.
- Leer el árbol por `\\wsl.localhost` (4 s) y la salida masiva a través de tmux (×4) son los dos cuellos de botella claros, y ambos apuntan a dar más peso al ayudante dentro de WSL.
