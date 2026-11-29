# 109 — Manual renderizado
**Objetivo:** El manual se muestra con `MdView`, con tabla de contenidos lateral y búsqueda; `docs/manual-usuario.md` sigue siendo la única fuente.
**Cubre:** FR-93 · S224.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 102, 106.
**Paralelizable con:** 114.
**Archivos a tocar:** `agm-ui/src/manual_view.rs`, `agm-ui/src/tabs/usage_manual.rs`, `agm-ui/src/md_view/` (solo API de TOC/scroll a ancla si falta).
**No tocar:** `docs/manual-usuario.md` (116), `agm-md`.
**Alcance — incluye:**
- `manual_view` pasa de `CodeView::new_static` a `MdView` con `include_str!` actual.
- TOC lateral de `Doc::headings()` (clic desplaza); búsqueda de texto con coincidencias resaltadas y salto siguiente/anterior.
- Tests de sincronía con el registro y de encabezados esperados siguen pasando sin cambios; se repinta al cambiar de tema.
**No incluye:** No incluye: contenido nuevo del manual (116), edición, exportación.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Rendimiento con 66 KB de manual (virtualización de la 102).
2. La búsqueda no debe instanciar todos los bloques.

**Criterios de aceptación**
- Given Ayuda → Manual, Then encabezados, tablas de atajos alineadas, bloques de código y enlaces se ven en los 3 temas (AC1).
- Given el test de atajos del registro, Then pasa (AC2).
- Given clic en la TOC, Then desplaza al encabezado (AC3).
- Given abrir el manual, Then < 100 ms (AC4, medición ligera; formal en 117).
- Given búsqueda «terminal», Then resalta y navega coincidencias.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Los tests existentes de `manual_view` + unitarias de TOC/búsqueda. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-93.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
