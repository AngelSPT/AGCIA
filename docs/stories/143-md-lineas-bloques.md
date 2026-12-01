# 143 — agm-md: línea de fuente de cada bloque
**Objetivo:** `agm_md::Doc` expone la línea de fuente de cada bloque de nivel 1 (aditivo) para sincronizar el desplazamiento de la vista previa.
**Cubre:** FR-99 (S317) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (f); `crates/agm-md/src/{model,parse}.rs`.
**Dependencias:** —. **Paralelizable con:** 142.
**Archivos a tocar:** `crates/agm-md/src/{model,parse}.rs` (+ tests).
**No tocar:** `agm-ui`.

**Supuestos**
- `block_lines: Vec<usize>` (0-based) paralelo a los bloques de nivel 1, vía `offset_iter`; las APIs actuales no cambian.

**Criterios de aceptación**
- Given un documento con encabezados, tablas y código, Then `block_lines` apunta a la línea inicial correcta de cada bloque.
- Given entrada vacía u hostil, Then sin pánico y vector coherente.
- Los tests existentes de `agm-md` pasan sin modificar.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
