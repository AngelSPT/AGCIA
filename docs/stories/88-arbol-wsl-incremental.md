# 88 — Árbol WSL incremental y snapshots compartidos
**Objetivo:** Que un evento del helper relista solo la carpeta afectada (como la ruta local) y que snapshots y filas no se clonen por fila.
**Cubre:** FR-72 · S252.
**Referencias:** architecture §14.2 (FR-72); S252; R59, R60.
**Dependencias:** 84
**Paralelizable con:** 87 (ola 3; zonas disjuntas).
**Archivos a tocar (88):** `crates/agm-proto/src/lib.rs` (`ListTreeReq.max_depth`, `FEATURE_TREE_DEPTH`), `crates/agm-helper/src/{main,tree}.rs`, `crates/agm-core/src/tree.rs` (hilo WSL, `TreeModel`, `TreeMsg`), `crates/agm-ui/src/tree_view.rs` y `tree_view/` (consumo de `Arc`).
**No tocar:** `helper_client.rs` y `conn()` (90), `term_view`, `tabs`.
**Alcance — incluye:**
- Protocolo aditivo: `ListTreeReq.max_depth: Option<u32>` con `#[serde(default)]` y `FEATURE_TREE_DEPTH="tree_depth"` en `HelloOk`; `PROTO_VERSION` no sube (test como el de `tmux`, `agm-proto`). El helper pasa `max_depth` a `agm_tree::walker`.
- Hilo WSL de `tree.rs`: con la feature, por cada `FsEvent` (rutas) se relista cada carpeta afectada con `max_depth=1` (dedup por ancestro) y se empalma con `splice_dir`; > 16 carpetas, `rename`, archivo de reglas o `splice_dir == false` ⇒ relista la raíz. Sin la feature, comportamiento actual.
- Snapshots como `Arc<[TreeEntry]>` (un `Arc` compartido hilo→UI); comparación `Arc::ptr_eq`+longitud antes de la igualdad profunda; `TreeModel::rebuild` con un único búfer de ruta, `Row.path: Arc<str>` y solo filas visibles (sin `join`/`clone` de nombre por fila).
- Contadores `relist_calls`, `rows_built`, `snapshot_clones` bajo `test-hooks`; `lock().unwrap()` de `tree.rs` → `lock_ok`.
**No incluye:** timeout/handshake (90); decoración git ni selección (solo sin regresión).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Equivalencia: el resultado incremental debe ser idéntico al listado completo en toda secuencia de eventos (carpetas nuevas, borradas, renombradas, `.gitignore` cambiado).
2. Helper antiguo sin `tree_depth`: degradar sin error (R60); no enviar el campo.
3. Carpeta colapsada/oculta o selección multi (FR-58…64) y `reveal` no deben romperse al cambiar `Row.path`.

**Criterios de aceptación**
- Given un evento en `a/b`, Then solo se relista `a/b` (contador) (FR-72 AC1).
- Given secuencias aleatorias de eventos sobre un árbol temporal, Then el árbol incremental es idéntico a la relista completa (FR-72 AC4).
- Given 50 000 entradas, When llega un evento aislado, Then el trabajo de reconstrucción en el hilo de UI es < 5 ms y el total < 20 ms (FR-72 AC2; medición de Dev solo como prueba de humo, la cifra oficial en la 97).
- Given selección, colapso y multiselección de v1.4, Then las pruebas existentes pasan sin cambios (FR-72 AC3).
- Given un helper antiguo (sin la feature), Then el árbol sigue funcionando con relista completa.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
**Pruebas:** unitarias de protocolo (`agm-proto`), del modelo y de equivalencia; helper real en WSL (`--include-ignored`). QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-72, S252, R59, R60.

## 🔗 Relacionado
[[84-check-fmt-lints]] · [[90-helper-conexion-robusta]] · [[97-cierre-v1-6-nfr]] · `docs/prd.md` §2g · `docs/architecture.md` §14
