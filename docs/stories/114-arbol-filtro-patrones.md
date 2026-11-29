# 114 — Arbol filtro patrones
**Objetivo:** Filtro incremental por nombre, «Ocultar ignorados» y patrones ocultos globales/por proyecto, sin relistar.
**Cubre:** FR-89 (b) · S220, S290.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 103, 104, 113.
**Paralelizable con:** 109.
**Archivos a tocar:** `agm-ui/src/tree_view/{mod,filter}.rs`, `agm-core/src/tree.rs` (`visible(entry)` puro, `globset`), `agm-ui/src/settings_view` (patrones y opción), `agm-core/Cargo.toml`.
**No tocar:** Protocolo (113), operaciones del árbol (FR-62) salvo la poda de selección.
**Alcance — incluye:**
- Escribir con el foco en el árbol abre el filtro (Esc cierra); `TreeModel::rebuild` aplica `visible` sobre lo cargado (ancestros de coincidencias incluidos), con límites de coste para 50 000 entradas.
- «Ocultar ignorados» (por defecto sí) usa 113; patrones glob en `config.toml` y por proyecto; un patrón nuevo oculta de inmediato.
- Selección: se poda lo no visible y las operaciones no actúan sobre filas ocultas (FR-62).
**No incluye:** No incluye: búsqueda de contenido (v1.8), operaciones nuevas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Rendimiento por pulsación (R-FR89 AC4: < 50 ms/50 000).
2. Conflicto con atajos de letra del árbol (comprobar el registro).
3. Glob inválido → aviso (103), no pánico.

**Criterios de aceptación**
- Given filtrar «tab», Then solo coincidencias y ancestros, sin leer disco (AC1).
- Given «Ocultar ignorados» desactivado, Then `target/` reaparece (AC2).
- Given un patrón añadido, Then se oculta de inmediato (AC3).
- Given 50 000 entradas, Then < 50 ms por pulsación (AC4, test puro).
- Given selección múltiple, Then lo filtrado se poda y nada oculto se opera (AC5).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias de `visible`/poda y del filtro incremental. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-89 (b).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
