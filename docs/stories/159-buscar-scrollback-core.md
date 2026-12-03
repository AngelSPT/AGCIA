# 159 — Buscar en el historial del terminal: modelo y cliente
**Objetivo:** Módulo puro `agm_core::termsearch` (estado de la búsqueda, coincidencia actual, siguiente/anterior, mapeo línea→fila visible, recaptura) y cliente del helper para `CAPTURE_REQ`.
**Cubre:** FR-109 (S334) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-core/src/{tmuxscroll.rs (Metrics, goto_line_for, ScrollRoute),helper_client.rs}`; story 150.
**Dependencias:** 150. **Paralelizable con:** 154.
**Archivos a tocar:** `crates/agm-core/src/{termsearch.rs,helper_client.rs,lib.rs}`.
**No tocar:** `agm-ui`; protocolo (150).

**Supuestos**
- S334: coincidencias como `{line, col, len}` sobre el buffer capturado (línea 0 = la más antigua); `visible_row(m, history, pos, height)` usa `offset = history − pos`; si `history_size` cambió desde la captura, se recaptura antes de saltar.
- Sin feature `capture` ⇒ resultado «actualiza el helper» (sin modo degradado por `wsl.exe`: 50 000 líneas por esa vía no cumplen < 300 ms).

**Criterios de aceptación**
- Given 3 coincidencias, Then `next`/`prev` recorren con vuelta circular y devuelven el `goto_line_for` correcto (AC1).
- Given una coincidencia a 10 000 líneas del fondo, Then el offset/posición calculados la dejan visible en el panel (AC1).
- Given cambio de `history_size`, Then el modelo pide recaptura; sin coincidencias ⇒ indicación «sin resultados» (AC5).
- Given helper antiguo, Then error accionable sin pánico.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 150): el helper responde `busy` si hay 2 capturas en vuelo (una obsoleta sigue ocupando hueco hasta terminar, ≤ ~4 s). El cliente debe aplicar debounce al teclear y reintentar tras `busy`. `col`/`len` vienen en caracteres Unicode, no en celdas.
