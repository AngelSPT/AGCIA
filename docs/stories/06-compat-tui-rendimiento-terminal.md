# 06 — Checklist TUI de Claude y rendimiento del terminal
**Objetivo:** cerrar la checklist PRD §4 y medir scroll masivo, redimensionado y cierre en el terminal único.
**Cubre:** FR-8 (completo), NFR-5, NFR-2/3.
**Dependencias:** 05.
**Alcance — incluye:** DEC 2026 (sin parpadeo), Kitty/teclado extendido o degradación documentada, redimensionado sin duplicar pantalla, selección/copia sin romper el ratón, scrollback, emoji/ancho doble, funcionamiento con y sin tmux; `docs/compat-tui.md` con la checklist marcada. **No incluye:** varios paneles.
**Criterios de aceptación**
- Given cada ítem de PRD §4, When se ejecuta con `claude` y `bash` (con/sin tmux), Then queda marcado ✓ o con degradación documentada.
- Given `cat` de 100 MB y `seq 1 5000000`, When `--bench throughput`, Then ≥ 60 fps y p99 de frame < 16,7 ms (marginal ≥ 30 fps).
- Given respuesta larga de `claude` a pantalla completa y arrastre del borde, Then sin parpadeo ni artefactos (`bench/visual.ps1`).
**Cómo verificar:** `--bench throughput`, `bench/visual.ps1`, `bench/altscreen.ps1`; JSON en `bench/results`.
**Notas de arquitectura:** architecture §6 (NFR 5); PRD §4.
