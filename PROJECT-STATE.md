# Estado del proyecto — gestor-multiproyecto

**Feature activa:** MVP — fase de arquitectura (spike completado y decisión cerrada 2026-11-19: docs/spike-decision.md)
**Fase:** implementacion

<!-- Fases válidas: idea | prd | arquitectura | stories | implementacion | qa | completado -->
<!-- Este archivo es la memoria del proyecto entre sesiones de Claude Code.  -->
<!-- Se actualiza tras completar cada story, ANTES de empezar la siguiente. -->

## Stories

| # | Story | Estado | Notas |
|---|-------|--------|-------|
| 01 | workspace-crates (docs/stories/01-workspace-crates.md) | pendiente | |
| 02 | fase-cero-tmux (docs/stories/02-fase-cero-tmux.md) | pendiente | |
| 03 | ventana-primer-frame (docs/stories/03-ventana-primer-frame.md) | pendiente | |
| 04 | core-ptyio-conpty (docs/stories/04-core-ptyio-conpty.md) | pendiente | |
| 05 | terminal-claude-gpui (docs/stories/05-terminal-claude-gpui.md) | pendiente | |
| 06 | compat-tui-rendimiento-terminal (docs/stories/06-compat-tui-rendimiento-terminal.md) | pendiente | |
| 07 | estado-reenganche (docs/stories/07-estado-reenganche.md) | pendiente | |
| 08 | pestanas-proyecto (docs/stories/08-pestanas-proyecto.md) | pendiente | |
| 09 | paneles-divisiones (docs/stories/09-paneles-divisiones.md) | pendiente | |
| 10 | persistencia-layout (docs/stories/10-persistencia-layout.md) | pendiente | |
| 11 | recuperar-claude-continue (docs/stories/11-recuperar-claude-continue.md) | pendiente | |
| 12 | helper-listtree-watch (docs/stories/12-helper-listtree-watch.md) | pendiente | |
| 13 | arbol-archivos (docs/stories/13-arbol-archivos.md) | pendiente | |
| 14 | visor-codigo (docs/stories/14-visor-codigo.md) | pendiente | |
| 15 | cierre-mvp-nfr (docs/stories/15-cierre-mvp-nfr.md) | pendiente | |

<!-- Estados: pendiente | en-progreso | completada | bloqueada -->

## Supuestos tomados por las personas

- S1 (entorno): PC de destino = Windows 11 build 26200, Intel Core 9 270H, RTX 5070 Laptop + Intel iGPU, 32 GB RAM; WSL2 Ubuntu con tmux 3.4 y Claude Code 2.1.327.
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
- S20 (PM): Fase cero = script+conf en `tmux/` (story 02). S21 (PM): NFR-6 aceptado en MVP; si falla n≥3, el parche vsync sube como story 16. S22 (PM): latencia por QPC interno (S11). Detalle: docs/stories/README.md.

## Bloqueos

(ninguno)

<!-- Formato de bloqueo: story, motivo del rechazo de QA, qué intentó Dev -->

## Métricas del ciclo

- Ciclos completados sin intervención: 0
- Stories rechazadas por QA: 0
- Notas de consumo de cuota: —

## Última sesión

- Fecha: 2026-11-19
- Resumen (stories): PM troceó el MVP en 15 stories (docs/stories/, índice en README.md) y cerró A1–A7 (S15–S22).
- Siguiente paso: implementación de la story 01 (workspace-crates); cada story pasa por Dev y QA como subagentes.
- Resumen previo (arquitectura): Architect redactó docs/architecture.md y S14; helper ListTree/Watch adelantado al MVP.
- Resumen previo (2026-11-19): arreglo de teclas muertas/IME en spike-gpui (`EntityInputHandler` en `TermView`, `on_key_down` solo para teclas especiales); verificado por inyección SendInput con teclado español en rutas a/b con y sin tmux (`spike/gpui/ime-test.ps1`), selftest sin cambios, latencia `claude` a n=200: 13,35/16,67 ms (antes 13,85/18,79). Pendiente del usuario: probar a mano las teclas muertas en la caja de `claude` y el IME CJK real. Detalle en docs/spike-resultados.md (final) y docs/spike-decision.md §4/§5.
- Resumen previo (2026-11-18): spike cerrado (punto 8). Decisión con las reglas del brief §5 en docs/spike-decision.md (enlazada desde docs/spike-resultados.md §0): GPUI + alacritty_terminal; ConPTY + tmux en el MVP; helper para árbol/eventos en v1; ruta b en v2. Ver S13. Pendiente del usuario: parpadeo en vivo (teclas muertas: ver resumen de 2026-11-19).
- Compilación en Windows: spike/sync-win.sh <subcarpeta> → C:\Users\angel\dev\gm-spike.
