# 162 — Tareas por proyecto: paleta, atajos y ejecución
**Objetivo:** Ejecutar tareas desde la paleta (`tarea: …`) y su atajo en un panel de terminal nuevo o existente elegido; sección «Tareas» en Ajustes con sugerencias; diálogo de confianza.
**Cubre:** FR-110 (S335) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/{palette.rs,settings_view/,tabs/panes_ops.rs (add_pane),tabs/keys.rs,term_view/paste.rs}`; `file_menu::Cmd` (`Cmd::Task(u16)`); stories 148, 156, 161.
**Dependencias:** 148, 156, 161. **Paralelizable con:** 167.
**Archivos a tocar:** `crates/agm-ui/src/{palette.rs,settings_view/*,tabs/*}`, `crates/agm-core/src/file_menu.rs`.
**No tocar:** `shortcuts.rs`; `tasks.rs` (161).

**Supuestos**
- Lectura de `tasks.toml` al abrir proyecto, al guardarlo en el editor y al abrir la paleta (comprobación de mtime); sin sondeo.
- Ejecutar = escribir `run_bytes` en el panel elegido (nuevo = `add_pane` Bash en `dir`); confirmación de confianza previa; sin sesión viva ⇒ aviso y nada se escribe.

**Criterios de aceptación**
- Given la tarea `pnpm dev` con un atajo válido, Then el atajo abre un panel y ejecuta el comando en la raíz tras la confirmación de confianza (AC1).
- Given la paleta, Then `tarea: …` lista las tareas del proyecto activo; las sugeridas aparecen solo en Ajustes y no se ejecutan sin acción (AC3).
- Given `tasks.toml` inválido, Then aviso y el proyecto sigue funcionando (AC4); atajos duplicados se rechazan (AC5).
- Given elegir un panel existente, Then el comando se escribe tal cual (sin interpolar el nombre) (AC2).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
