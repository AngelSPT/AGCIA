# NOTAS - prototipo F2 (Tauri v2 + xterm.js WebGL)

Código desechable; cifras en `docs/spike-resultados.md`. Línea base web frente a GPUI.

## Arquitectura
- Tauri 2 + Vite/TypeScript. Frontend: `@xterm/xterm` 6 con `addon-fit`, `addon-unicode11` y `addon-webgl` (el WebGL solo se activa mientras el terminal es visible, `IntersectionObserver`; se recupera de pérdida de contexto).
- Backend (`src-tauri/src/main.rs`): `portable-pty` 0.9 sobre ConPTY (`conpty.dll`+`OpenConsole.exe` copiados junto al exe por `build.rs`) lanzando `wsl.exe ... tmux -L agm-tauri new -A -s tauri-N [claude]`. Solo ruta a.
- Flujo de datos: hilo lector (PTY → buffer compartido con contrapresión de 2 MiB) → hilo emisor que agrupa cada ~4 ms y envía por `Channel<InvokeResponseBody::Raw>` (binario, sin JSON) → `term.write`. El frontend confirma con `ack_term` cada 128 KiB (límite de 4 MiB sin confirmar). Entrada: `invoke("write_term", bytes, {headers:{id}})` con cuerpo crudo.
- Árbol virtualizado a mano (pool de filas + `scrollTop`) con `list_tree` (`ignore`) por UNC. Bench: escenarios en `main.ts` y `bench_finish` en Rust escribe el JSON; calibración de relojes JS↔Rust (`elapsed_ms`, offset por RTT mínimo, ±0,3-0,4 ms).

## Problemas encontrados
- Rendimiento de salida masiva: xterm.js+WebView2 limitan a ~120 fps y ~20 MiB/s sin tmux (3-4x más lento que GPUI/WT en `cat` 100 MB) y con tmux ≈ 21 s por 100 MB.
- El harness con `--reps 10` en `seq` sin tmux se colgaba de forma intermitente (causa no investigada); se midió con procesos de 1 repetición.
- Memoria: cada app arrastra los `msedgewebview2` (57 procesos con 10 terminales, 181 MB de Private WS: marginal frente a NFR-4). Arranque a primer frame ≈ 840 ms (falla NFR-1), aunque la ventana vacía sale en ~136 ms.
- Los ids de terminal empiezan en 1 (no en 0) en el JS; el modo remoto (`--remote-file`) escribe en el 1.
- El cierre de la ventana mata el hijo (`CloseRequested` → `kill_all` → `exit`); comprobado: no quedan `spike-tauri`, `msedgewebview2` propios ni `OpenConsole`. Las sesiones tmux sobreviven (a propósito).

## Rarezas de la API
- Las órdenes con cuerpo binario usan `Request` con cabeceras (`id`) porque los argumentos JSON serían demasiado lentos para teclas/pegados grandes; las de salida usan `Channel` con `Raw`.
- Shift+Enter y Ctrl+V/Ctrl+C requieren `attachCustomKeyEventHandler` (Shift+Enter → `ESC CR`; Ctrl+V deja pasar el evento `paste` para que xterm emita DEC 2004).
- `performance.now` (JS) y `Instant` (Rust) son relojes distintos: toda medición cruzada necesita calibración. El rAF de WebView2 llega casi al parsear (t1→t2r ≈ 0,7 ms frente a ≈ 3 ms en GPUI).
- IME: xterm.js usa un `textarea` oculto, así que la composición funciona "gratis" (pendiente de comprobar a mano).

## Qué reutilizaríamos
- Si se eligiera web: el esquema de `Channel` binario + agrupado de 4 ms + ack, y la calibración de relojes. El resto (árbol, bench) solo como referencia.
- Como línea base: su latencia en bash (6,7-7 ms p50, ≈ 2 ms mejor que GPUI) es la cifra a igualar.
