# 163 — Plantillas de layout por proyecto: guardar y aplicar
**Objetivo:** Comandos «Guardar layout como plantilla» y «Aplicar plantilla» (paleta y Ajustes), con confirmación antes de reemplazar y sin matar sesiones vivas.
**Cubre:** FR-111 (S333) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/{panes.rs (TabPanes::from_state),tabs/panes_ops.rs,tabs/startup.rs,palette.rs}`; `agm-core/src/{layout.rs,model.rs (open_folder_excluding),library.rs}`; stories 155, 162.
**Dependencias:** 155, 162. **Paralelizable con:** —.
**Archivos a tocar:** `crates/agm-ui/src/{panes.rs,tabs/panes_ops.rs,tabs/menus.rs,palette.rs}`, `crates/agm-core/src/file_menu.rs`.
**No tocar:** `library.rs` (155); `shortcuts.rs`; persistencia `state.json` (sin cambios de formato).

**Supuestos**
- S333: aplicar crea sesiones tmux con nombres frescos (nunca reutiliza ni mata); «pestaña nueva» = otra pestaña de la misma carpeta (`open_folder_excluding`); «pestaña actual» exige confirmación y deja vivas las sesiones antiguas hasta confirmar.
- Los comandos iniciales se escriben en los paneles `bash` tras arrancar (como las tareas, sin Intro implícito salvo el de `run_bytes`); los paneles `claude` arrancan limpios.

**Criterios de aceptación**
- Given un layout 2×1 con 3 paneles guardado como plantilla, Then aplicarlo en otra pestaña reproduce estructura y proporciones (AC1).
- Given una plantilla con `pnpm dev` en un panel bash, Then se ejecuta en ese panel y `claude` no se lanza salvo que el panel sea de tipo claude (AC2).
- Given aplicar sobre una pestaña con sesiones vivas, Then pide confirmación y no mata nada sin ella (AC3).
- Given reiniciar la app, Then las plantillas siguen y el layout resultante se persiste con el mecanismo existente (AC4, AC5).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
