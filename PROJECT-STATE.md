# Estado del proyecto — gestor-multiproyecto

**Feature activa:** spike de rendimiento — reanudado (2026-11-18)
**Fase:** prd

<!-- Fases válidas: idea | prd | arquitectura | stories | implementacion | qa | completado -->
<!-- Este archivo es la memoria del proyecto entre sesiones de Claude Code.  -->
<!-- Se actualiza tras completar cada story, ANTES de empezar la siguiente. -->

## Stories

| # | Story | Estado | Notas |
|---|-------|--------|-------|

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

## Bloqueos

(ninguno)

<!-- Formato de bloqueo: story, motivo del rechazo de QA, qué intentó Dev -->

## Métricas del ciclo

- Ciclos completados sin intervención: 0
- Stories rechazadas por QA: 0
- Notas de consumo de cuota: —

## Última sesión

- Fecha: 2026-11-18
- Resumen: spike reanudado. Hechos los puntos 1, 2 y 7 (run-tauri.ps1) de docs/spike-resultados.md §3: latencia con definición común t0/t1/t2r/t2p (empate en claude ≈13–14 ms p50; ruta b sin ventaja en latencia, n=600), arranque GPUI separado de WSL (primer frame b ≈320 ms, a ≈450 ms; Tauri ≈840 ms) y throughput (GPUI 1,5–4× más rápido que Tauri). Commits 3bd2833 y 613225e. En curso: puntos 3+4 (RAM, idle, NFR-7, línea base WT) con un subagente Dev.
- Siguiente paso: cuando terminen los puntos 3+4, puntos 5 (árbol vía helper), 6 (verificación visual claude / alt-screen tmux), NOTAS.md del 7 y, al final, 8 (informe y decisión según brief §5). Compilación en Windows: spike/sync-win.sh <subcarpeta> → C:\Users\angel\dev\gm-spike.
