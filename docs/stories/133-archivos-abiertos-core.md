# 133 — Modelo de archivos abiertos, historial y cerrados
**Objetivo:** Módulo puro `agm_core::openfiles::OpenFiles` y su forma persistida en `state.json` (`Tab.files`, `serde(default)`).
**Cubre:** FR-97 (S230, S314) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (d); `crates/agm-core/src/state.rs` (`Tab::file`); patrón de 91/93/115.
**Dependencias:** —. **Paralelizable con:** 132.
**Archivos a tocar:** `crates/agm-core/src/openfiles.rs` (nuevo), `lib.rs`, `crates/agm-core/src/state.rs`.
**No tocar:** `agm-ui`.

**Supuestos**
- `FileTab{path,line,col,top}`; historial de posiciones ≥ 50 (Atrás/Adelante, descarta duplicados consecutivos); pila de cerrados ≤ 20 que guarda cursor.

**Criterios de aceptación**
- Given abrir 3 archivos, Then 3 pestañas con el activo correcto; abrir uno ya abierto lo activa.
- Given 60 saltos, Then Atrás recorre ≥ 50 entradas y Adelante las rehace.
- Given cerrar y `reopen`, Then devuelve el último con su cursor; la pila no pasa de 20.
- Given un `state.json` antiguo sin `files`, Then carga sin error.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
