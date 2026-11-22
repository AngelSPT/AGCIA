# Estado del proyecto — gestor-multiproyecto

**Feature activa:** v1 (MVP completado 2026-11-20). En curso: story 17 (marca en la app) + PRD v1 con rediseño visual (elegancia como eje)
**Fase:** implementacion

<!-- Fases válidas: idea | prd | arquitectura | stories | implementacion | qa | completado -->
<!-- Este archivo es la memoria del proyecto entre sesiones de Claude Code.  -->
<!-- Se actualiza tras completar cada story, ANTES de empezar la siguiente. -->

## Stories

| # | Story | Estado | Notas |
|---|-------|--------|-------|
| 01 | workspace-crates (docs/stories/01-workspace-crates.md) | completada | 8a97499; QA aprobada a la 1.ª (docs/qa/01.md) |
| 02 | fase-cero-tmux (docs/stories/02-fase-cero-tmux.md) | completada | b178645; QA aprobada a la 1.ª (docs/qa/02.md). Pendiente usuario: checklist PRD §4 en WT |
| 03 | ventana-primer-frame (docs/stories/03-ventana-primer-frame.md) | completada | aa7d57e + fix 8828747 (vendor gpui-pre-windows con vsync bajo demanda = S21, iGPU, DirectWrite sin checkForUpdates). QA 1.ª: arranque p50 133 ms, idle 0,01 % (docs/qa/03.md) |
| 04 | core-ptyio-conpty (docs/stories/04-core-ptyio-conpty.md) | completada | 329f21c; QA aprobada a la 1.ª (docs/qa/04.md; 6 observaciones no bloqueantes para la 05) |
| 05 | terminal-claude-gpui (docs/stories/05-terminal-claude-gpui.md) | completada | ad09f85; QA 1.ª (docs/qa/05.md). Latencia app p50 11 ms = marginal (riesgo); mojibake con VK_PACKET → revisar en 06 |
| 06 | compat-tui-rendimiento-terminal (docs/stories/06-compat-tui-rendimiento-terminal.md) | completada | b2469e2; QA 1.ª (docs/qa/06.md): NFR-5 p99 ≤ 10,8 ms, idle 0,009 %. Para la 15: `--remote-file` tras flag de bench, harness por PID |
| 07 | estado-reenganche (docs/stories/07-estado-reenganche.md) | completada | 80aba3f; QA 1.ª (docs/qa/07.md). Overflow u8 DIM en term_view.rs pasado a la 06 |
| 08 | pestanas-proyecto (docs/stories/08-pestanas-proyecto.md) | completada | 569d92e + fce7a80 + b75287d + e9ab024; aprobada en ronda 4 tras 3 rechazos (homónimas/no ASCII; inyección en wsl.exe; formato tmux en -s). docs/qa/08.md |
| 09 | paneles-divisiones (docs/stories/09-paneles-divisiones.md) | completada | 91a77d9 + a5c483c; aprobada en ronda 2 tras 1 rechazo (docs/qa/09.md). RAM 10 paneles 111 MB. Obs: selección arrastrada fuera deja tmux en modo copia → se corrige en la 10 |
| 10 | persistencia-layout (docs/stories/10-persistencia-layout.md) | completada | 798c779 + 4eac4fb; aprobada en ronda 2 tras 1 rechazo (docs/qa/10.md). NFR-7 p50 1029 ms (host de hoy; binario r1 ~1008), NFR-1 162 ms. Obs: ratio -5 se acota (no cae a 1 panel); ~9,8 MB/panel con arranque de todas las pestañas → valorar tope en la 11 |
| 11 | recuperar-claude-continue (docs/stories/11-recuperar-claude-continue.md) | completada | c81f42f; QA aprobada a la 1.ª (docs/qa/11.md, e1ddcfb). Criterio 1 con kill-server (no wsl --shutdown: había sesiones del usuario). NFR-7 1,1–1,45 s. Para la 15: aviso de recuperación casi invisible con claude real (TUI limpia pantalla, ~1,2 s); umbral 15 s cuenta desde el lanzamiento; log "viva" también para bash muerto |
| 12 | helper-listtree-watch (docs/stories/12-helper-listtree-watch.md) | completada | 1073df9 + fix 4e2a80e; QA rechazo 1 y aprobada en ronda 2 (docs/qa/12.md) |
| 13 | arbol-archivos (docs/stories/13-arbol-archivos.md) | completada | 2d7ef79 + 956aede (crate agm-tree); aprobada en ronda 2 tras 1 rechazo (docs/qa/13.md). WSL 21 k: 199 ms listado, refresco ~1 ms; helper se recupera en ~0,75 s |
| 14 | visor-codigo (docs/stories/14-visor-codigo.md) | completada | c33a544 + b76c7c4; aprobada en ronda 2 tras 1 rechazo, CONDICIONADA (docs/qa/14.md, 9516aaa): escritorio bloqueado → pendiente usuario: Ctrl+P/paleta con teclado real, teclas muertas 040A sin fuga a tmux, resaltado visual, rueda, ×/Esc. 1 MB listo 9–15 ms; NFR-1 p50 169 ms. Obs: INPUT_BLOCKED static global; techo max 64 MiB holgado |
| 15 | cierre-mvp-nfr (docs/stories/15-cierre-mvp-nfr.md) | completada | 350b285 + 0dfa850; QA aprobada a la 1.ª CONDICIONADA (docs/qa/15.md, c5785dd). NFR-1…7 reproducidos sin Falla (NFR-2 app p50 9,8–10,0 ms = marginal). deny OK, 0 GPL. 4 defectos menores de harness/registro (mvp.ps1 recuento claude 0/10 roto; cifra NFR-7 doc≠JSON; tests helper saltados sin aviso visible; escenario sin proyecto Windows) → story 16. Pendiente usuario: compat.ps1 ±Tmux e IME con escritorio desbloqueado, visor 14, wsl --shutdown real |
| 16 | cierre-defectos-qa15 (docs/stories/16-cierre-defectos-qa15.md) | completada | c43c07e; QA aprobada a la 1.ª (docs/qa/16.md, c048708). Huecos del backlog (QA 06/07/11) y obs. de QA 16 añadidos por el orquestador a docs/stories/README.md. compat.ps1 completo: 36/30 fallos con escritorio bloqueado (mismo patrón que QA 15, no atribuible) |
| 17 | marca-agcia-en-app (docs/stories/17-marca-agcia-en-app.md) | completada | 8906cdf; QA aprobada a la 1.ª (docs/qa/17.md, ff3f448). Obs. para 23: print! panic con tubería rota (os error 232); WM_DPICHANGED no recarga iconos; banner de log 'agm' y DEFAULT_PROJECT 'agm' visibles |
| 18 | spike-a2-permisos-stdout (docs/stories/18-spike-a2-permisos-stdout.md) | completada | c6d272c; QA aprobada a la 1.ª (docs/qa/18.md, eb36e4c). A2 = SÍ (A8 cerrada). QA corrigió: el hook NO se mata al responder en el TUI (limpiar pending por PreToolUse/PostToolUse/Stop). Riesgos añadidos a stories 26 y 30 por el orquestador. settings.json real intacto |
| 19 | deuda-ux-sesiones-gate (docs/stories/19-deuda-ux-sesiones-gate.md) | completada | 879f308; QA aprobada a la 1.ª (docs/qa/19.md, 678f556) con teclado/ratón reales. DECISIÓN PENDIENTE DEL USUARIO: × y Ctrl+Shift+W matan claude sin confirmar (QA recomienda confirmar si hay proceso distinto del shell en primer plano, o 'cerrar sin matar'); ¿retirar Ctrl+Shift+K? |
| 20 | deuda-ux-paleta-teclado (docs/stories/20-deuda-ux-paleta-teclado.md) | completada | 7e2d478 + 005dc33; QA aprobada a la 1.ª con D1 menor (docs/qa/20.md) corregido en 005dc33 (clic fuera cierra la paleta, foco previo; gate19/20 actualizados, click 13/13 con ratón real). S41 en architecture |
| 21 | agm-theme-tokens (docs/stories/21-agm-theme-tokens.md) | completada | 42de7c6 + efd1a21; QA aprobada a la 1.ª con D1/D2 (docs/qa/21.md) corregidos: detector ampliado (130 literales, 120 pendientes para la 23), excepciones por línea, matriz UX de pares, tokens! macro. Selección terminal #3D3028→#322721 y ANSI 8 #6E6E6E→#737373 por contraste |
| 22 | fuentes-syntect-latencia (docs/stories/22-fuentes-syntect-latencia.md) | completada | 2e0fd1c + 86561e0; QA 1 APROBADA (docs/qa/22.md, c7cbddf). Fix S45: variante NL sin ligaduras, celda 18 px (141×42), THIRD-PARTY-LICENSES + `agcia --licenses` (D2), JSON de la puerta versionados (D1). Re-pasada A10: Δ app p50 NL−Cascadia +0,02 ms, NFR-1 +5,1 ms, RAM +5,0 MB. NFR-2 ~11,5 ms = deriva del host (Marginal) |
| 23 | marco-rediseno-migracion (docs/stories/23-marco-rediseno-migracion.md) | completada | 3fee36a…2ebf1c2 + b755826 + c79ff2d + 68fe8b9; aprobada en ronda 2 tras 1 rechazo (docs/qa/23.md, 1e30c96). no_literals bloqueante (solo ventana 1200×800 exceptuada); marco según maqueta (S46); terminal 13 px; diálogo de cierre S42; K guarda/restaura layout completo. NFR-1 +1 ms, RAM +0,21 MB, NFR-2 +0,7 ms (13,9; Marginal; 2/10 rondas ~38 ms → vigilar en 36). Obs: >20 desacopladas → sesiones vivas sin entrada |
| 24 | estados-vacios-movimiento (docs/stories/24-estados-vacios-movimiento.md) | completada | 4a88582…8f31e42, merge en master; aprobada en ronda 3 (+3b) tras 2 rechazos (docs/qa/24.md, 3d231be). 4 estados vacíos con foco de teclado; Motion bajo demanda (wakeups=0 en reposo, SPI_GETCLIENTAREAANIMATION); panel muerto conserva salida (remain-on-exit con nonce por lanzamiento, confirmación #{pane_dead}, código real, respawn sin -k) con «Continuar/Nueva conversación» (S47); velo 45 %. NFR-6 ≤0,078 %, NFR-1 +1 ms. check.sh completo OK tras fusionar con 34 |
| 25 | arbol-visor-paleta-rediseno (docs/stories/25-arbol-visor-paleta-rediseno.md) | completada | 6705001 + df2a09f, merge en master; QA aprobada a la 1.ª con 2 BAJA corregidas (docs/qa/25.md, f1c0dd3). Iconos por tipo (glifo 18 px en caja 14), sin guías (maqueta), cabecera visor, paleta 8 filas con lupa/contador/pie; resaltado fg.primary/acento solo activa. Visor 1 MB <27 ms, árbol 42 ms, NFR-1 +3 ms, NFR-6 ≤0,057 %. Pendiente: capturas despues2-arbol/paleta (escritorio bloqueado; bench/shot25.ps1) |
| 26 | helper-hooks-receptor (docs/stories/26-helper-hooks-receptor.md) | completada | 00525be + a2bb352; aprobada en ronda 2 tras 1 rechazo (docs/qa/26.md, c3107ca). inotify 0 eventos sobre hook.sock real; ataque de fallback bloqueado; PermissionRequest→allow real con claude 2.1.330. settings.json real intacto. Pendiente usuario (antes de la 29): reinstalar helper y decidir install-hooks real |
| 27 | helper-git-agents (docs/stories/27-helper-git-agents.md) | completada | e7947a9 + 3bbe9f7; aprobada en ronda 2 tras 1 rechazo (docs/qa/27.md, af2afb3). Ráfagas 12/50/200 sin wrap; árbol de procesos muerto en Linux y Windows (taskkill /T); .git/HEAD e index sin bucle. Para la 32: untracked cuenta entradas, n/d sin reintento, Job Object en Windows |
| 28 | estado-sesiones-panel-modelo (docs/stories/28-estado-sesiones-panel-modelo.md) | completada | a101891 + 50301d7; aprobada en ronda 2 tras 1 rechazo (docs/qa/28.md, 95cc013) con claude real: peor atasco ~9 s, ningún turno vivo dado por Done. O1/O2/O4 (busy→Working, waitingFor input, driver) añadidas a la story 29 |
| 29 | panel-global-ui (docs/stories/29-panel-global-ui.md) | pendiente | v1-04 (tras puerta estética del usuario) |
| 30 | bandeja-permisos (docs/stories/30-bandeja-permisos.md) | pendiente | v1-05 |
| 31 | notificaciones-windows (docs/stories/31-notificaciones-windows.md) | pendiente | v1-06 |
| 32 | integracion-agf (docs/stories/32-integracion-agf.md) | en-progreso | v1-07. ae4fa6e + c7d312d + 4749813 (rama worktree-agent-a96e0dfb92051d77a, sin merge); en QA ronda 1. Parser agf tolerante; insignia en barra de estado (+ tooltip de pestaña); rama y M/A/? en barra y árbol (tope 2000); «git n/d»; insignia ~150 ms tras editar; GitMonitor reintenta 2× |
| 33 | editor-core (docs/stories/33-editor-core.md) | completada | v1-08 (adelantada). 3131650; QA aprobada a la 1.ª (docs/qa/33.md, 5350684), sin defectos. Riesgo aceptado: xattr/ACL y enlaces duros no se conservan en WSL. O1/O3–O8 añadidas a la 34 |
| 34 | editor-ui (docs/stories/34-editor-ui.md) | completada | 6ece119…22799d9 + b6f9c18 + aab83e9, merge en master; aprobada en ronda 2 tras 1 rechazo (docs/qa/34.md, 0d620c3). Modo edición, W-1252/CRLF byte a byte, conflicto C/R/S, confirmación al cerrar, teclas muertas/AltGr reales sin fuga; frame p99 ≤5,9 ms (equipo quieto); tecla→pintado editor ~18 ms vs terminal ~12 (→36). O1/O3/O5–O8 resueltas, O4 no (R11). Deuda: focus_now re-enfoca a 10/60/200 ms (GPUI desenfoca tras cerrar diálogo/paleta) |
| 35 | vigilante-arbol-windows (docs/stories/35-vigilante-arbol-windows.md) | completada | a6e76a0 + afd0057, merge ef19123; aprobada en ronda 2 tras 1 rechazo (docs/qa/35.md, b9d4535). CPU ráfaga 20k node_modules ~60 % → ~1 % núcleo; reflejo p50 ~43 ms; Windows: recursivo en raíz con filtro, ráfaga → por directorio 60 s (rename con hijos bloqueado en esa ventana: aceptado); .git solo señal git; 0 eventos perdidos en transiciones |
| 36 | rendimiento-vsync-frio (docs/stories/36-rendimiento-vsync-frio.md) | en-progreso | v1-09 |
| 37 | cierre-v1-nfr (docs/stories/37-cierre-v1-nfr.md) | pendiente | v1-09 |

<!-- Estados: pendiente | en-progreso | completada | bloqueada -->

## Supuestos tomados por las personas

- S1 (entorno): PC de destino = Windows 11 build 26200, Intel Core 9 270H, RTX 5070 Laptop + Intel iGPU, 32 GB RAM; WSL2 Ubuntu con tmux 3.4 y Claude Code 2.1.327 (2.1.329 el 2026-11-20).
- S2 (toolchain, verificado 2026-11-18): Windows tiene rustc/cargo 1.100.0 (msvc), VS Build Tools 2022 17.14.37 con VC Tools + Windows SDK 10.0.26100, Node 26.13 y pnpm 11.1. cargo.exe se invoca por ruta completa (%USERPROFILE%\.cargo\bin) hasta reiniciar WSL. Compilación de prueba MSVC OK. El fallo de winget fue solo la actualización a 17.14.45 (irrelevante).
- S9 (orquestador): el código del spike vive en el repo WSL (`spike/`) y se sincroniza a una carpeta de Windows para compilar con cargo.exe (evita rutas UNC en build scripts).
- S10 (usuario): responder siempre en español.
- S12 (orquestador): binarios conpty.dll/OpenConsole.exe del NuGet Microsoft.Windows.Console.ConPTY no se versionan (gitignore); el .nuspec queda en spike/gpui/vendor/conpty para saber qué versión descargar.
- S11 (usuario): sin Typometer; latencia medida internamente (QPC tecla→eco PTY→Present). Vídeo con móvil solo si hay empate (< 5 ms).
- S3 (brief): el 'suelo de latencia de ConPTY' es hipótesis; objetivo partido en <10 ms dentro de la app y ≤30 ms extremo a extremo. Finalistas del spike: Rust+GPUI+alacritty_terminal vs Tauri+xterm.js (WT como control); rutas PTY (a) ConPTY+tmux y (b) ayudante WSL por pipes.
- S4 (PM): el PRD es agnóstico de stack salvo NFR; los NFR del brief son la puerta de decisión del spike. Marginales definidos por métrica.
- S5 (PM): distribución solo personal, sin firma; usuario único.
- S6 (PM): Fase cero (tmux + tmux.conf) es independiente de la app y base de persistencia del MVP.
- S7 (PM): coste/tokens por sesión es "mejor esfuerzo" (depende de la status line); edición ligera llega en v1, el MVP es visor.
- S8 (PM, corregido por orquestador): hooks globales de usuario ⇒ el panel ve y responde permisos de cualquier sesión claude en WSL, incl. las de `agf` (mapeo por cwd); se añade NFR-7 (restauración <2 s con 10 paneles).
- S13 (Architect, spike): stack = Rust + GPUI (gpui-pre fijado) + alacritty_terminal con núcleo sin UI (regla (i) del brief §5; Tauri falla NFR-1 con 838 ms). Terminales por ruta (a) ConPTY + tmux en el MVP; la ruta (b) no gana por latencia (+2 %, n=600), FR-18 queda en v2 (adelantable por NFR-1); el helper en WSL entra en v1 para árbol/inotify (≈200× más rápido que UNC). Gate de teclas muertas del español SUPERADO (InputHandler implementado; verificado a mano por el usuario 2026-11-19). Parpadeo en vivo verificado OK por el usuario (2026-11-19). Decisión CERRADA. Riesgos: CPU en reposo (0,75–0,90 %, hilo vsync, n=1), NFR-1 marginal, licencia/madurez de GPUI.
- S14 (Architect, 2026-11-19): workspace agm-core (sin UI) / agm-ui (GPUI) / agm-proto / agm-helper (Linux) / agm-app; ConPTY+tmux tras trait PtyIo (helper PTY en v2); ListTree/Watch del helper ADELANTADOS al MVP por FR-5 (hooks/status line v1 vía socket Unix + `agm-helper hook`); protocolo helper v1 (Hello); EntityInputHandler obligatorio, primer frame antes de ConPTY (<300 ms), CPU de GPUI aceptada en MVP (parche vsync en v1), licencia gpui-pre* verificada Apache-2.0; ver docs/architecture.md.
- S15 (PM): helper ListTree/Watch (protocolo v1) en el MVP (A1), story 12. S16 (PM): A2 (decisión por stdout del hook) = spike pequeño como primera story v1; no bloquea el MVP.
- S17 (PM): visor con `syntect` (A6). S18 (PM): A4/A5 aceptadas, A7 no bloquea. S19 (PM): terminales siempre WSL+tmux; `C:\x` ⇒ cwd `/mnt/c/x`; árbol Windows en proceso.
- S23 (usuario, 2026-11-20): checklist manual del MVP (compat/ime, visor 14, wsl --shutdown real) dado por pasado; fuente de respaldo Nerd Font pasa a v1. MVP cerrado.
- S24 (usuario, 2026-11-20): nombre del programa = AGCIA; logo = variante B «<A>» (corchetes de código en blanco/negro + «A» beige con neurona como travesaño; a ≤32 px sin neurona). Paleta: beige arcilla #D9A07A, negro #111111, blanco #FFFFFF; tipografías Space Grotesk / JetBrains Mono. Lienzo: https://claude.ai/artifact/38hYAP72R1r8j3JAcsKSnK. Pendiente: exportar SVG/.ico, icono de app/ventana y renombrado en código/docs.
- S25 (usuario, 2026-11-20): orden: story 17 (marca en la app); luego v1 por el camino recomendado (v1-01 spike A2 permisos por stdout ∥ story de deuda UX; FR-12→13→15; FR-16, FR-17; rendimiento/pulido con vsync, CPU árbol y Nerd Font al final). Además planificar un REDISEÑO VISUAL: limpio, elegante, que inspire software/IA/desarrollo; la elegancia es la piedra central de la UI; Claude Desktop solo como idea de referencia; marca AGCIA (brand/).
- S26–S31 (PM, v1): ver docs/prd.md §7 (rediseño visual FR-21…24 central; tokens en v1-02 antes del panel; tema oscuro principal; fuentes OFL embebidas; nombre AGCIA visible/agm interno; FR-19 a v1). Hitos v1-01…v1-09 en docs/prd.md §6b. Preguntas abiertas respondidas en S32.
- S32 (usuario, 2026-11-20): terminal con Nerd Font (JetBrainsMono Nerd Font propuesta); sin tema claro en v1; puerta estética con capturas del panel global antes de FR-12/FR-24; FR-14 a v2. Reflejado en docs/prd.md y comunicado al Architect.
- S33–S40 (Architect, v1; renumerados para no chocar con S32 del usuario): ver docs/architecture.md §8 (crate agm-theme; un receptor de hooks; 'trabajando' con hora de inicio; git Windows solo con git local; EOL mixtos normalizan tras confirmar; paleta pasa a Ctrl+Shift+P; agf sin trama nueva; puerta estética del panel por el usuario). Decisiones abiertas A8 (veredicto A2), A10 (puerta de latencia Nerd Font), A11, A12; riesgos R7–R12.
- S42 (usuario, 2026-11-20): cerrar pestaña con claude (u otro proceso en primer plano) activo PIDE CONFIRMACIÓN; se implementa en la story 23 con el diálogo de la maqueta. Ctrl+Shift+K: pendiente de decisión (propuesta: recuperar su significado original de la 08 = cerrar SIN terminar las sesiones).
- S43 (usuario, 2026-11-20): MAQUETA v1 APROBADA («hermosa, así me gusta») = puerta estética superada para el marco y el panel global (brand/canvas/Workspace|Panel|Componentes.dc.html; docs/ux-direccion-visual.md). Se adoptan las recomendaciones UX que la maqueta aplica: beige para «esperando permiso», barra de título nativa oscura, panel global como pestaña fija «Panel». Ctrl+Shift+K: el usuario dice «Deja Ctrl+Shift+K» → se mantiene, con la propuesta (cerrar SIN terminar sesiones).
- S44 (orquestador, 2026-11-20): `Notification idle_prompt` tras un Stop NO pasa la sesión a WaitingInput (seguiría Done): evitaría un aviso de Windows por cada turno terminado (FR-15). WaitingInput solo por notificaciones de input/elicitation. Reversible si el usuario prefiere lo contrario.
- S45 (orquestador, 2026-11-20, tras QA 22): terminal y visor SIN ligaduras (variante oficial JetBrainsMono NL Nerd Font Mono); alto de celda del terminal ajustado al aprobado en docs/ux-direccion-visual.md (13/18) para no perder filas. Reversible si el usuario prefiere ligaduras.
- S46 (usuario, 2026-11-21, tras QA 23): Ctrl+Shift+K guarda y restaura el layout completo de la pestaña al reabrir la carpeta (S43 literal); terminal a 13 px (token y maqueta; revierte el 14 de S45); la maqueta aprobada manda sobre el doc UX (barras en #111111, foco de panel gris #6E6E6E, cabecera por panel); «No volver a preguntar» sin revertir en UI y ANSI 2/4 aceptados para v1.
- S47 (usuario, 2026-11-22, tras QA 24): al terminar el proceso de un panel se CONSERVA la última salida (atenuada, con banda de acción); en paneles claude el usuario elige «Continuar conversación» (--continue, primaria) o «Nueva conversación». Por S46: atajo Ctrl+Shift+T (la maqueta se corrige), radio md en todos los botones, marca «<A>» en texto por ahora.
- S20 (PM): Fase cero = script+conf en `tmux/` (story 02). S21 (PM): NFR-6 aceptado en MVP; si falla n≥3, el parche vsync sube como story 16. S22 (PM): latencia por QPC interno (S11). Detalle: docs/stories/README.md.

## Bloqueos

(ninguno)

<!-- Formato de bloqueo: story, motivo del rechazo de QA, qué intentó Dev -->

## Métricas del ciclo

- Ciclos completados sin intervención: 0
- Stories rechazadas por QA: 16 (34×1, 24×2, 23×1, 35×1, 12×1, 08×3, 09×1, 13×1, 10×1, 14×1, 26×1, 27×1, 28×1)
- Notas de consumo de cuota: —

## Última sesión

- Fecha: 2026-11-22
- Resumen: 2026-11-21/22: 22, 33, 35, 23, 25, 34 y 24 completadas (check.sh completo OK en master). 32 en QA ronda 1; 36 en Dev.
- Siguiente paso: QA 32 y QA 36; 34 (con O1/O7/O8 de QA 33) y 36. Antes de la 29 (driver del modelo + O1/O2) y antes de editar en WSL (el helper instalado no tiene write_file): usuario reinstala helper y decide install-hooks real. Limpieza manual pendiente (kill 1230227, carpetas agm-dev17b/agm-qa17, pestaña agm06v).
