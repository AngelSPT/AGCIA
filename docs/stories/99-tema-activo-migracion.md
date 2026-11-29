# 99 — Tema activo migracion
**Objetivo:** Sustituir el `&'static Theme` único por un tema activo conmutable sin coste en el camino caliente y migrar todos los consumidores; sin temas nuevos todavía (solo Oscuro registrado), comportamiento y píxeles idénticos a v1.6.
**Cubre:** FR-81 (núcleo) · S273–S278, S290.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** —.
**Paralelizable con:** 101.
**Archivos a tocar:** `agm-theme/src/lib.rs` (+`dark.rs`: extraer `METRICS`), `agm-core/src/{term,viewer}.rs`, `agm-ui` (los 16 archivos con `dark()`), `agm-ui/src/theme.rs`, `agm-ui/src/term_view/{paint,rows}.rs`, `agm-app/src/main.rs`.
**No tocar:** `agm-proto`, helper, `config.toml` (la persistencia llega en la 103/104).
**Alcance — incluye:**
- `agm_theme`: `ThemeId`, `THEMES`, `active()`, `active_id()`, `set_active(id)->bool` (idempotente), `generation()`; `const METRICS` compartido con `..METRICS` (S276).
- Migrar las 46 llamadas `dark()` de producción a `active()` (o `cx.theme()` en vistas); `term.rs` (`def_fg/def_bg/ansi`/OSC 4/10/11) y `viewer::theme_from_tokens` (cacheado por generación, S278).
- `agm-ui::theme::set_theme(id, cx)`: `set_active` + `Global` espejo + un solo `cx.refresh_windows()` (S274); `ShapeKey.theme_gen = generation()` y, al cambiar, `force_full` + vaciar `RowCache` (líneas y runs, S277).
- Inventario escrito (en el informe de la story) de TODAS las cachés con color resuelto y su invalidación (R76).
- Test grep: 0 usos de `dark()` en producción (S275).
**No incluye:** No incluye: temas Claro/VS Code (100), persistencia/ajustes (103/104), zoom.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Colores mezclados tras conmutar por una llamada olvidada (R75) o por una caché no invalidada (R76).
2. `active()` en el camino caliente: sin lock ni asignación; verificar con el bench `test-hooks` que `paint` no empeora.
3. Tests paralelos que cambien el global: los de conmutación se serializan con un `Mutex` de test.

**Criterios de aceptación**
- Given solo el Oscuro registrado, When `active()`, Then devuelve `&DARK`; `set_active(Dark)` devuelve `false` y no sube la generación.
- Given un hilo que llama a `set_active` con un segundo tema de prueba (`cfg(test)`), Then `generation()` sube una vez y `ansi(i)`/`def_bg()` devuelven los del nuevo.
- Given un cambio de generación, When el terminal pinta, Then `plan_shape` re-forma todas las filas y los colores de `RowData.runs` son los nuevos (test puro de invalidación por cada eje: fuente, escala, tema).
- Given el repo, Then `grep dark()` fuera de tests/ejemplos = 0 (test).
- Given capturas del Oscuro antes/después, Then idénticas (QA); idle sin wakeups nuevos.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias puras (`agm-theme`, `plan_shape`, `term.rs`). QA FOCALIZADO ≤ 40 min (S84): diff + criterios; sin mediciones.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-81 (núcleo).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
