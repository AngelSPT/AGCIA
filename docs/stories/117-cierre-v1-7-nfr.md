# 117 — Cierre v1 7 nfr
**Objetivo:** Cierre de v1.7: única story con mediciones (S84), con helper reinstalado; valida NFR-1/2/4/6/7/10, NFR-8/9 en los 3 temas y el coste de temas, zoom, filtro y Markdown.
**Cubre:** FR-94 · S227, S273.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 99–116.
**Paralelizable con:** —.
**Archivos a tocar:** `docs/` (resultados, `docs/checklist-manual.md`), `bench/`, `docs/qa/117.md`; sin código de producción salvo correcciones mínimas justificadas.
**No tocar:** Funcionalidad nueva.
**Alcance — incluye:**
- Reinstalar el helper (autoinstalable de la 110 y `scripts/install-helper.sh`), comprobar versión y features (`tree_depth`, `tree_ignored`) y solo entonces medir (S84).
- Medir: NFR-1/2/4/6/7/10 sin empeorar frente a v1.6; idle 5 min en cada tema con 0 wakeups extra; conmutar tema 20 veces con 10 terminales sin crecimiento de RAM > 10 MB; manual de 100 KB sin caída de frames; abrir manual < 100 ms; filtro del árbol < 50 ms con 50 000 entradas.
- NFR-8/NFR-9 en «Pasa» para los 3 temas; capturas QA de cada pantalla en cada tema.
- `docs/checklist-manual.md` ampliado con temas, DPI, notificaciones (clic y «No molestar») y helper embebido.
**No incluye:** No incluye: correcciones de rendimiento (si algo regresa, story aparte).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Mediciones con helper antiguo (B3): reinstalar primero.
2. Binario `test-hooks` frente a release (R67 de §14): medir además con release puro.
3. Instalar el release mide con la ruta de reconexión del helper embebido.

**Criterios de aceptación**
- Given el cierre, Then NFR-1/2/4/6/7/10 siguen en «Pasa» o no empeoran y se documenta (FR-94).
- Given idle 5 min en Oscuro/Claro/VS Code, Then 0 wakeups extra.
- Given 20 conmutaciones de tema con 10 terminales, Then RAM ≤ +10 MB (NFR-10).
- Given los 3 temas, Then NFR-8 y NFR-9 pasan y las capturas no muestran texto ilegible.
- Given la limpieza de Windows (CLAUDE.md), Then no quedan copias ni `target\` tras medir.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Mediciones con los scripts de `bench/` y el informe `docs/qa/117.md`. QA completo permitido (es el cierre).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-94.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
