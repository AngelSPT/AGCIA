# 135 — Búsqueda global: protocolo y motor del helper
**Objetivo:** Mensajes aditivos `SEARCH_REQ 0x14`/`SEARCH_DATA 0x94`/`SEARCH_CANCEL 0x15`, feature `search`, y motor `agm_tree::grep` (rg --json o recorrido propio) con streaming y cancelación.
**Cubre:** FR-96 (S229, S311, S312) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (c); `crates/agm-proto/src/lib.rs` (patrón `STAT_REQ`, `FS_CANCEL`), `agm-helper/src/main.rs`, `agm-tree`.
**Dependencias:** —. **Paralelizable con:** 136.
**Archivos a tocar:** `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/{main,search}.rs`, `crates/agm-tree/src/grep.rs` (+ `lib.rs`, Cargo: `regex`).
**No tocar:** `agm-ui`, `agm-core` (137).

**Supuestos**
- Resultados en lotes con `done`/`truncated`; tope 5 000 resultados.
- `rg` por vector de args (jamás shell); sin `rg`: `ignore::WalkBuilder` + `regex`, límite de 5 s y exclusiones por defecto (.gitignore, node_modules, target).
- `PROTO_VERSION` sigue en 1; helper antiguo ignora el tipo.

**Criterios de aceptación**
- Given un repo de prueba, Then devuelve coincidencias con `path/line/col/text` correctas en ambos motores.
- Given cancelación, Then el motor se detiene y responde `done`.
- Given `node_modules`/`target`, Then no aparecen por defecto; filtros incluir/excluir (glob) funcionan.
- Given tope superado, Then `truncated=true`.
- Test de aditividad: `HelloOk` antiguo sin `search` se parsea y `PROTO_VERSION==1`.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
