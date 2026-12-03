# 170 — Cierre conjunto v1.7→v1.9: NFR y rendimiento diferido de v1.8
**Objetivo:** Única story con mediciones de toda la serie: valida NFR-1/2/4/5/6/7/10 de master final frente a v1.7 y los AC de rendimiento de v1.8 (diferidos por S321) y de v1.9, con el helper reinstalado.
**Cubre:** FR-113 (S84, S321, S340) · architecture §18.
**Referencias:** docs/stories/117-cierre-v1-7-nfr.md (metodología); docs/architecture.md §17.3–17.4 (R90, R92, R93, R95, R96), §18.4 (R102, R107, R114); `bench/`; `docs/v1-7-resultados.md`; v1.7 = merge de la 117 (`554ce50`).
**Dependencias:** 148–169. **Paralelizable con:** —.
**Archivos a tocar:** `docs/` (`docs/v1-9-resultados.md`, `docs/checklist-manual.md`), `bench/`, `docs/qa/170.md`; sin código de producción salvo correcciones mínimas justificadas.
**No tocar:** Funcionalidad nueva; correcciones de rendimiento (si algo regresa, story aparte).

**Supuestos**
- Alcance — mediciones: NFR-1/2/4/5/6/7/10 de master final frente a v1.7 sin empeorar (n = 10, release puro y `test-hooks` según la 117); idle 5 min con 6 sesiones y cola activa = 0 wakeups extra; RAM con 10 paneles < +10 MB (NFR-10); NFR-3/NFR-5 sin cambios dentro del ruido.
- AC diferidos de v1.8 (S321): búsqueda en archivo con 50 000 líneas < 100 ms; tecla del editor p99 < 16 ms con multicursor, diff y vista previa abiertos; RAM de 20 ranuras (FR-97 AC6); diff de 50 000 líneas con marcas < 250 ms o aviso; vista previa MD sin congelar; búsqueda global y cancelación < 100 ms.
- AC de v1.9: historial de 200 sesiones < 500 ms (FR-105 AC1); buscar en 50 000 líneas de scrollback < 300 ms sin bloquear la UI (FR-109 AC2); panel con 10 sesiones sin wakeups ni sondeo extra.
- Reinstalar el helper (con backup `*.agm-bak` del anterior) y comprobar versión y features (`search`, `git_show`, `transcripts`, `capture`) antes de medir (B3); limpieza de Windows según CLAUDE.md (copia de `sync-win.sh`, `target\`, ejecutables, `%TEMP%\agm-*`) y borrar el `target/` del worktree tras fusionar.

**Criterios de aceptación**
- Given el cierre, Then NFR-1/2/4/5/6/7/10 siguen en «Pasa» o no empeoran frente a v1.7 y se documenta en `docs/v1-9-resultados.md` (FR-113).
- Given los AC de rendimiento diferidos de v1.8 y los de v1.9, Then cada uno consta medido con su resultado y pasa o se abre story aparte.
- Given idle 5 min con 6 sesiones y cola activa, Then 0 wakeups extra; RAM con 10 paneles < +10 MB.
- Given manual y registro de atajos, Then están al día (169) y el checklist manual se ejecuta y se anota.
- Given la limpieza de Windows (CLAUDE.md), Then no quedan copias ni `target\` tras medir.
- QA completo permitido (es el cierre): informe en `docs/qa/170.md` y `scripts/check.sh` verde.

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
