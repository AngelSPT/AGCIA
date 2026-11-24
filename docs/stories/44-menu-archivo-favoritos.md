# 44 — Menú «Archivo»: favoritas, recientes y «Abrir carpeta…» (S57, S70, S71, S81)
**Objetivo:** la UI de FR-29/30: menú desplegable «Archivo» en la barra de título con «Abrir carpeta…», Favoritas y Recientes, más la paleta de comandos.
**Cubre:** FR-29, FR-30, FR-27 (acciones en paleta), NFR-1, NFR-2, NFR-6, NFR-8, NFR-9; S70, S71, S81; R19.
**Dependencias:** 40, 43. Paralelo con 42 (no tocan los mismos ficheros: `window_frame.rs`/overlay propio).
**Alcance — incluye:**
- Botón «Archivo» `flex_none` ENTRE la marca y la zona `window_control_area(Drag)` de `window_frame::titlebar` (fuera del `div` Drag); overlay propio de `WorkspaceView` (`deferred` bajo la barra, `on_mouse_down_out` cierra, `ModalGuard`) con «Abrir carpeta…», Favoritas y Recientes (★/☆ y «×» por fila, «Borrar recientes», filas inexistentes atenuadas con aviso).
- **Apertura (S81):** clic, `Ctrl+Shift+O` y `Alt+F` SOLO con el foco fuera del terminal; con el foco en un terminal Alt+F sigue yendo a readline. Dentro: flechas, Enter, Esc.
- «Abrir carpeta…» = `cx.prompt_for_paths` (IFileOpenDialog) con `gate.block()` mientras espera y `focus_pending` al volver; acepta UNC de WSL. Cancelar no hace nada.
- Paleta con prefijo `>` (fuente `Commands`, ≤ 8): «Abrir Claude aquí», «Nuevo terminal», «Fijar/Quitar carpeta como favorita», «Borrar recientes»; el estado vacío `NoProjects` las reutiliza (opcional).
**No incluye:** menú «Nuevo/Guardar/Salir» (S70), cambios a la zona de arrastre/botones de la story 38, lógica del almacén (story 43).

**Riesgos técnicos que Dev y QA deben cubrir**
1. El botón fuera de la zona `HTCAPTION` recibe ratón; el hit-test de la 38 no regresiona (arrastre, doble clic, Snap, botones de ventana); los 8 px superiores del botón redimensionan (se hereda, el teclado es el camino fiable).
2. Alt+F con foco en terminal llega a readline; con foco fuera abre el menú (prueba con `AGM_TEST_SCRIPT`).
3. El selector nativo no bloquea el hilo GPUI; GPUI desenfoca tras el diálogo (deuda 34): foco restaurado.
4. Contraste NFR-8 de filas atenuadas y tokens (NFR-9); sin animación en reposo.
5. Rutas inexistentes sin error; apertura < 300 ms sin contar el arranque del terminal.

**Criterios de aceptación**
- Given clic en «Archivo», Ctrl+Shift+O o Alt+F con foco fuera del terminal, Then se abre; Alt+F con foco en el terminal no abre y readline recibe la tecla; Esc o clic fuera cierra; flechas/Enter navegan.
- Given «Abrir carpeta…», Then se abre el selector nativo y la elegida se abre como pestaña (o se enfoca); cancelar no hace nada.
- Given fijar/quitar una favorita, Then se refleja de inmediato y persiste tras reiniciar; un clic abre en < 300 ms o enfoca sin duplicar.
- Given una carpeta inexistente, Then sale atenuada con aviso y puede quitarse sin error.
- Given la barra de la story 38, Then arrastre, doble clic y botones de ventana siguen igual (capturas en `docs/qa/44/`).
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; checklist manual en Windows 11 (menú, teclado, selector, foco, barra de título); capturas; arranque/latencia/idle antes y después. QA valida contra FR-29/30 y §9.3.
**Notas de arquitectura:** §9.3; S81 (Alt+F), R19.

## 🔗 Relacionado
[[38-barra-titulo-personalizada]] · [[43-folders-store-recientes]] · [[42-terminales-cierre-confirmado]] · `docs/prd.md` FR-29, FR-30, S70, S71, S81
