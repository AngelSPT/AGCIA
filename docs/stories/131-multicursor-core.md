# 131 — Núcleo de multicursor
**Objetivo:** Módulo puro `agm_core::cursors::CursorSet`: selecciones normalizadas (orden estable, fusión de solapadas), siguiente coincidencia, todas las coincidencias, selección en columna y traslado de selecciones a través de un `Plan`.
**Cubre:** FR-101 (S234, S318) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (h); `search.rs` (128), `editor.rs` (127).
**Dependencias:** 127, 128. **Paralelizable con:** 130.
**Archivos a tocar:** `crates/agm-core/src/cursors.rs` (nuevo), `lib.rs`.
**No tocar:** `agm-ui`.

**Supuestos**
- `Sel{anchor,head}` en caracteres; el principal es el último añadido.
- `map_through(&[(Range,String)])` recalcula las posiciones tras una edición múltiple.

**Criterios de aceptación**
- Given `add_next_occurrence` ×3 sobre «foo», Then 3 selecciones; escribir «bar» (vía `batch`) reemplaza las 3.
- Given selecciones solapadas o adyacentes, Then se fusionan y el orden es estable.
- Given 1 000 selecciones, Then `map_through` es lineal (test sin cronometrar, tamaño fijo).
- Given `column` de (l1,c3) a (l5,c6), Then 5 selecciones, acotadas a la longitud de cada línea.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
