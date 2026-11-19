# NOTAS - prototipo F1 (GPUI + alacritty_terminal)

Código desechable; cifras en `docs/spike-resultados.md`. Esto es lo que se aprendió construyéndolo.

## Arquitectura
- `gpui-pre` 0.3.12 (espejo de GPUI de Zed publicado en crates.io, fijado con `=`) + `gpui_platform`; emulación VT con `alacritty_terminal` 0.26 (`Term` + `Processor`). Compila solo en Windows (MSVC, `build.sh` sincroniza a `C:\Users\angel\dev\gm-spike`).
- `term.rs`: `TermShared` (Arc) = `Mutex<Inner{Term, Processor}>` + contadores. Un hilo lector por PTY parsea **bajo el lock** y avisa (`poke` → canal `futures` → `cx.notify()` de esa vista). `TermView` pinta con un `canvas`: snapshot de la rejilla bajo el lock → runs de texto por fila/atributos (`shape_line` con ancho forzado para dobles) + `paint_quad` para fondos y cursor. Entrada: un único manejador de teclado (el de la app y el de la inyección del bench).
- `pty.rs`: trait `PtyIo` con dos rutas. **a**: ConPTY con `conpty.dll`+`OpenConsole.exe` empaquetados (carga por ruta absoluta) y `wsl.exe ... tmux -L agm new -A -s spike-N`. **b**: `Helper` = `wsl.exe -d Ubuntu -- agm-helper --stdio` con pipes, trama binaria (`helper/PROTOCOL.md`); multiplexa PTYs y, desde el punto 5, `ListTree`/`Watch`.
- `tree.rs`: árbol con `uniform_list` + `ignore` en un hilo (por UNC; la vía buena es `ListTree` del helper). `bench.rs`: escenarios `--bench startup|latency|throughput|selftest|treehelper|remote|dump` que escriben JSON y salen solos.

## Problemas encontrados
- **Arranque**: ~290 ms entre `main()` y el primer render son de GPUI/DirectX, antes de tocar el terminal. El primer frame útil queda en 320 ms (b) / 450 ms (a): marginal frente a NFR-1.
- **CPU en reposo 0,7-0,9 % de un núcleo sin repintar**: contadores en reposo = 0 lecturas, 0 bytes, 0 paints en 60 s, y aun así el proceso gasta CPU. Causa: el hilo `VSyncProvider` de `gpui-pre-windows` hace `DwmFlush()` + `RedrawWindow(RDW_INVALIDATE)` a cada vsync (~165 Hz) mientras la ventana es visible; la ventana despierta con cada `WM_PAINT` aunque no se dibuje nada. Es del framework, no del terminal.
- ConPTY (ruta a): 5 procesos por panel (wsl.exe, conhost, OpenConsole, wslhost) y creación síncrona en el hilo de UI (+100-130 ms al primer frame con 6 terminales).
- tmux con `ESC[?1049h`: el autotest daba "alt-screen falla con tmux" y era un falso negativo (ver resultados): tmux deja la terminal externa en pantalla alternativa siempre.
- `claude` trata `texto + \r` que llegan juntos como pegado: el `\r` pasa a ser salto de línea, no envío. Al inyectar prompts hay que enviar el `\r` aparte.

## Rarezas de la API
- Binario con `windows_subsystem = "windows"`: sin consola, hay que loguear a fichero (`AGM_LOG`).
- `Window::on_next_frame` corre al inicio del siguiente tick, antes de dibujar (útil como aproximación a Present, no es Present).
- Sin `InputHandler` propio no hay IME: el texto llega por `KeyDownEvent.key_char`; la composición (japonés/chino) no está implementada.
- `uniform_list` pide un `cx.processor(...)` y los hijos clicables necesitan `.id(...)`; los `Entity` se actualizan desde un `cx.spawn` que consume el canal de avisos.
- Compilación incremental de la app ~5 s; la primera, minutos.

## Qué reutilizaríamos
- La separación `TermShared` (estado + hilo lector) / `TermView` (render) y el patrón aviso→`notify`.
- El trait `PtyIo`, el helper y su protocolo (ya con árbol y watch), y el harness de bench y los scripts de `spike/bench/`.
- No reutilizaríamos el árbol por UNC, el ConPTY síncrono en el hilo de UI ni el pintado por runs sin caché de líneas (añadir caché por fila sucia antes de escalar).
