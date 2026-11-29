# 101 — Agm md analisis
**Objetivo:** Crear el crate puro `agm-md`: CommonMark + tablas GFM → árbol de bloques/inlines, sin gpui, reutilizable por el manual (109) y la vista previa de v1.8.
**Cubre:** FR-92 (a) · S223, S279.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** —.
**Paralelizable con:** 99.
**Archivos a tocar:** `crates/agm-md/{Cargo.toml,src/lib.rs,src/model.rs,src/parse.rs,tests/corpus.rs}`, `Cargo.toml` (miembro), `deny.toml` solo si `cargo deny` exige excepción justificada.
**No tocar:** `agm-ui`, `agm-core`, `agm-theme`.
**Alcance — incluye:**
- Dependencia `pulldown-cmark` (MIT; opciones tablas/tachado/tareas; HTML = texto); alta con `cargo deny check` (R79).
- `parse(&str) -> Doc`: `Block::{Heading{level,id,inlines}, Paragraph, List{ordered,start,items,task}, Table{aligns,head,rows}, Code{lang,text}, Quote, Rule, Image}` e `Inline::{Text, Code, Emph, Strong, Strike, Link, Image, Break}`; `Doc::headings()` con ids por slug estable.
- Límites: anidado ≤ 32, bloques ≤ 1 M; recorte con marca `Truncated`; vacío y entrada hostil (NUL, UTF-8 raro, `[`×1e5) sin pánico ni coste superlineal.
- Corpus ≥ 30 casos (todos los elementos, anidados, alineaciones `:--`/`:-:`/`--:`, HTML como texto) + `docs/manual-usuario.md` parseado sin pánico.
**No incluye:** No incluye: render GPUI (102), resaltado (lo hace el render con `agm-core::viewer`), HTML embebido.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Licencias/avisos de `pulldown-cmark` y sus dependencias (R79).
2. Rendimiento: 100 KB de manual < 20 ms en `cargo test` release; sin recursión sin límite.

**Criterios de aceptación**
- Given el corpus, Then el árbol coincide con lo esperado en los 30 casos (FR-92 AC1).
- Given tabla con alineaciones mixtas, Then `Table.aligns` = [Left, Center, Right].
- Given entrada vacía/hostil/gigante, Then no hay pánico y se recorta con `Truncated`.
- Given `<script>x</script>` o `<b>`, Then se devuelve como `Text` literal (nunca estructura HTML).
- Given `cargo deny check`, Then pasa con `pulldown-cmark` añadido.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias y de corpus en `agm-md`. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-92 (a).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
