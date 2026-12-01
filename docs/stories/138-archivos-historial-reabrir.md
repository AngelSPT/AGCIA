# 138 — Historial Atrás/Adelante y reabrir cerrado
**Objetivo:** Alt+←/Alt+→ navegan el historial de posiciones, Alt+Shift+T reabre el último cerrado con su cursor, y el historial se alimenta en cada salto.
**Cubre:** FR-97 · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (d); `openfiles.rs` (133), ranuras (136).
**Dependencias:** 136. **Paralelizable con:** 139.
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/{editing,filebar}.rs`, `crates/agm-core/src/file_menu.rs` (comandos Atrás/Adelante/Reabrir).
**No tocar:** `shortcuts.rs`.

**Supuestos**
- Salto = abrir otro archivo, `goto` o clic de enlace; no los movimientos de cursor.

**Criterios de aceptación**
- Given dos archivos y saltos, Then Alt+← vuelve a la posición/archivo anterior (≥ 50 entradas).
- Given cerrar y Alt+Shift+T, Then se restaura con su cursor.
- Given Alt+Shift+T con foco en terminal, Then no actúa (scope Editor).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
