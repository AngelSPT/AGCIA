# 15 — Cierre MVP: NFR, checklist y licencias
**Objetivo:** ejecutar el harness completo y confirmar los criterios MVP del PRD §5.
**Cubre:** NFR-1…NFR-7, criterio de licencias, PRD §5 MVP.
**Dependencias:** 01–14.
**Alcance — incluye:** `idle.ps1` n ≥ 3 con 6 `claude` (5 min) y `idle-breakdown.ps1` si falla; `startup.ps1`, `ram.ps1`, throughput, latencia y restauración con 10 paneles; `cargo deny check licenses`; resumen `docs/mvp-resultados.md`; registrar en PROJECT-STATE. **No incluye:** parche vsync (backlog v1).
**Criterios de aceptación**
- Given build release, When corro todo el harness, Then NFR-1…6 sin "Falla" (NFR-6 media < 1 % en n ≥ 3; arranque < 300 ms p50 de primer frame).
- Given `cargo deny check`, Then sin GPL en el árbol de `agm-app`.
- Given el escenario MVP de PRD §5 (3 proyectos, reinicio de WSL), Then pasa entero.
**Cómo verificar:** `bench/*.ps1` (JSON en `bench/results`), `scripts/check.sh`.
**Notas de arquitectura:** architecture §5–§6.
