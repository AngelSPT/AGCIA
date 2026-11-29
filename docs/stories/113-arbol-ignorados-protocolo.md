# 113 — Arbol ignorados protocolo
**Objetivo:** Soporte aditivo para listar también lo ignorado por `.gitignore`, marcándolo, sin cambiar el comportamiento por defecto.
**Cubre:** FR-89 (a) · S290.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** —.
**Paralelizable con:** 107.
**Archivos a tocar:** `agm-proto/src/lib.rs` (`ListTreeReq.show_ignored`, bit 1 de flags, `FEATURE_TREE_IGNORED`), `agm-tree/src/lib.rs`, `agm-helper/src/tree.rs`, `agm-core/src/tree.rs` (ruta Windows y cliente).
**No tocar:** `tree_view` (114), `PROTO_VERSION` (sigue en 1).
**Alcance — incluye:**
- `ListTreeReq.show_ignored: Option<bool>` (`#[serde(default)]`) y `FEATURE_TREE_IGNORED`; con `true` el walker no aplica `git_ignore` y marca cada entrada ignorada (vía `Filter`) en el bit 1; `TreeEntry.ignored`.
- Helper antiguo ⇒ la app lo detecta por feature y degrada («requiere actualizar el helper»). Por defecto `false` = comportamiento actual.
- Test de compatibilidad de protocolo (como `tree_depth`/`tmux`) y de equivalencia con el listado actual cuando `show_ignored=false`.
**No incluye:** No incluye: UI de filtro/patrones (114), `.gitignore` global ni reglas de usuario.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Árbol hinchado con `node_modules`/`target` (R87).
2. Rutas incrementales (88) deben respetar el flag.
3. Compatibilidad con helper antiguo.

**Criterios de aceptación**
- Given `show_ignored=false`, Then el resultado es idéntico al de v1.6 (test de equivalencia).
- Given `show_ignored=true`, Then `target/` aparece con `ignored=true`.
- Given helper sin la feature, Then el cliente no envía el campo y degrada.
- Given eventos del watcher con `show_ignored=true`, Then no se pierden cambios en rutas ignoradas.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias de protocolo/walker/Filter. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-89 (a).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
