# 145 — Recarga externa conserva deshacer/rehacer
**Objetivo:** Cuando FR-50 recarga en silencio un archivo cambiado en disco, la recarga entra como UNA operación deshacible en vez de vaciar la pila.
**Cubre:** FR-102 (S235) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (i); `code_view/extwatch.rs` (`adopt_doc`, `reload_in_place`, `reload_memo`), `Document::adopt_external` (127).
**Dependencias:** 127, 136. **Paralelizable con:** 144.
**Archivos a tocar:** `crates/agm-ui/src/code_view/extwatch.rs`, `crates/agm-core/src/editor.rs` (solo ajustes menores).
**No tocar:** `code_view.rs` salvo el cableado mínimo; `filewatch.rs` (política).

**Supuestos**
- Recarga silenciosa = sin cambios locales; con cambios locales manda la banda «Recargar / Mantener los míos» sin cambios.
- Tras la recarga `dirty` sigue `false` hasta deshacer (R97).

**Criterios de aceptación**
- Given cambio externo en disco con el documento limpio, Then se recarga y Ctrl+Z devuelve el texto previo.
- Given cambios locales, Then sigue la banda de FR-50.
- Given deshacer la recarga, Then el documento queda sucio y guardar sobrescribe el disco con el texto previo (con la comprobación de hash vigente).
- Given recargas encadenadas, Then la pila no crece sin tope (UNDO_MAX).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
