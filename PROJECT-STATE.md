# Estado del proyecto — gestor-multiproyecto

**Feature activa:** análisis comparativo de stacks (brief)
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
- S2 (toolchain): el usuario instalará en Windows rustup + VS Build Tools 2022 (C++ + Windows SDK); se compila con cargo.exe invocado desde WSL.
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
- Resumen: análisis completo (docs/investigacion/stacks-*.md, docs/brief.md). Recomendación: Rust+GPUI. PRD en curso.
- Siguiente paso: PRD → spike (cuando el toolchain esté instalado) → arquitectura
