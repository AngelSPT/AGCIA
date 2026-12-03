# 166 — Adaptadores de Codex y Gemini en el modelo del panel
**Objetivo:** Hacer que el panel de sesiones acepte sesiones de otros proveedores: campo `HookEvent.agent`, `agm-helper hook --agent <id>`, despacho `agm_core::agents` y adaptadores aislados `codex.rs` y `gemini.rs`.
**Cubre:** FR-108 (S338) · architecture §18.
**Referencias:** docs/architecture.md §18.1–18.2; `agm-core/src/{claude.rs,panel.rs,sessions.rs (fg_argv)}`; `agm-proto` (`HookEvent`); `agm-helper/src/hook.rs`; `agm-helper/src/usage.rs` (R29). Verificar en este PC: `codex --help` (0.169.0), `gemini hooks --help` (0.46.0).
**Dependencias:** 150, 151. **Paralelizable con:** 156.
**Archivos a tocar:** `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/{main.rs,hook.rs}`, `crates/agm-core/src/{agents.rs,codex.rs,gemini.rs,panel.rs,lib.rs}`, fixtures nuevos.
**No tocar:** `claude.rs` (sin cambios, AC4); `agm-ui`; instalación de hooks (167).

**Supuestos**
- S338: `HookEvent.agent` opcional (`serde(default)`, ausente = `claude`); `Session.agent: AgentId` (por defecto Claude). Formatos de Codex/Gemini sin verificación previa (R29/R109): el Dev captura fixtures con las versiones instaladas y mapea solo eventos que entienda; el resto se ignora.
- Sin hooks, la sesión se detecta por el proceso en primer plano (`sessions::fg_argv`/`parse_fg`) al abrir o refrescar el Panel (cadencia existente, sin temporizador nuevo) y se marca «en ejecución»/«n/d».

**Criterios de aceptación**
- Given un `codex` en primer plano en un panel, Then aparece en el modelo con `agent = Codex` y estado «en ejecución» (AC1, AC2).
- Given eventos de hook de Codex/Gemini de las fixtures, Then el estado cambia según la tabla del adaptador; campos desconocidos no fallan.
- Given un `HookEvent` sin `agent`, Then se interpreta como Claude y todos los tests de `claude.rs`/`panel.rs` pasan sin tocarse (AC4).
- Given un helper antiguo, Then ignora `--agent` sin romper (compatibilidad aditiva); `PROTO_VERSION == 1`.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
