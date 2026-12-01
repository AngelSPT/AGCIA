# 137 — Búsqueda global: cliente y ejecución local
**Objetivo:** `agm_core::gsearch`: lanzar y cancelar búsquedas contra el helper (feature `search`) o en proceso (Windows), con modelo de resultados agrupado por archivo.
**Cubre:** FR-96 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (c); `agm-core/src/helper_client.rs`, `agm_tree::grep` (135).
**Dependencias:** 135. **Paralelizable con:** 136.
**Archivos a tocar:** `crates/agm-core/src/{gsearch,helper_client}.rs`, `lib.rs`.
**No tocar:** `agm-ui`.

**Supuestos**
- Sin feature `search` ⇒ error tipificado «requiere actualizar el helper».
- Windows: mismo motor en un hilo con `AtomicBool` de cancelación.

**Criterios de aceptación**
- Given un proyecto Windows de prueba, Then resultados en streaming y cancelación < 100 ms.
- Given helper doble sin la feature, Then el error tipificado.
- Given resultados, Then `group_by_file` conserva el orden y los totales.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
