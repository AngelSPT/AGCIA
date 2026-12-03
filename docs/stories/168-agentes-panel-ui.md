# 168 — Codex y Gemini en el panel de sesiones: interfaz
**Objetivo:** Mostrar el proveedor (etiqueta/icono con el color de proveedor de `usage_view/charts.rs::agent_color`) y el estado degradado de Codex/Gemini en las filas del panel, y ofrecer «Reanudar» solo donde el proveedor lo soporta.
**Cubre:** FR-108 (S338) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/{panel_view.rs,usage_view/charts.rs (agent_color),tabs/*}`; `agm-core/src/{agents.rs,history.rs}`; stories 154, 165, 166, 167.
**Dependencias:** 154, 165, 166, 167. **Paralelizable con:** 169.
**Archivos a tocar:** `crates/agm-ui/src/{panel_view.rs,tabs/*}`.
**No tocar:** Adaptadores (166); `claude.rs`; `shortcuts.rs`.

**Supuestos**
- Reanudar: Claude `--resume <id>`, Codex `resume <id>` (UUID validado), Gemini no (`--resume` es por índice, S338); el historial de Codex/Gemini no se lista si no hay formato verificado.
- Colores solo de tokens del tema (NFR-9); capturas QA en los 3 temas.

**Criterios de aceptación**
- Given un `codex` abierto en un panel, Then la fila muestra su etiqueta de proveedor y «en ejecución» (o su estado por hooks) (AC1).
- Given sin hooks del proveedor, Then estado degradado sin error (AC2); «Instalar hooks» cubre los soportados (AC3).
- Given una sesión de Gemini, Then «Reanudar» no se ofrece (AC5); en Claude y Codex sí.
- Given los 3 temas, Then NFR-8/9 se cumplen.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
