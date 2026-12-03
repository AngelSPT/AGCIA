# 154 — Historial de sesiones y reanudar: interfaz
**Objetivo:** Sección «Historial» del panel de sesiones por proyecto (carga perezosa al abrirla, búsqueda y filtro), botón «Reanudar» que abre un panel nuevo con `--resume <id>` sin tocar la sesión actual, `Ctrl+Shift+A` y comando de paleta.
**Cubre:** FR-105 (S327, S328) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/{panel_view.rs,tabs/panes_ops.rs (add_pane),tabs/menus.rs}`; `agm-core/src/file_menu.rs` (`Action`, `Cmd`); stories 148, 152, 153.
**Dependencias:** 148, 152, 153. **Paralelizable con:** 159.
**Archivos a tocar:** `crates/agm-ui/src/{panel_view.rs,tabs/panes_ops.rs,tabs/menus.rs}`, `crates/agm-core/src/file_menu.rs`.
**No tocar:** `shortcuts.rs` (148); modelo (153); `code_view*`.

**Supuestos**
- Carga asíncrona (fuera del hilo de UI) solo al abrir la sección o cambiar el filtro; sin sondeo ni temporizadores; los títulos viven solo en memoria.
- «Reanudar» solo para proveedores que lo soportan (aquí Claude; Codex lo añade la 168).

**Criterios de aceptación**
- Given un proyecto con 200 sesiones, Then el historial aparece sin congelar la UI (carga en segundo plano; la medida < 500 ms se verifica en la 170).
- Given «Reanudar» sobre la 3.ª sesión, Then se abre un panel nuevo del proyecto correcto con `claude --resume <id>` y el panel actual no cambia (AC2).
- Given `Ctrl+Shift+A` o la paleta, Then se abre el historial del proyecto activo; `--continue` desde «Continuar conversación» sigue igual (AC5).
- Given un proyecto sin sesiones o helper antiguo, Then estado vacío/aviso accionable.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (Dev 153): `Tab.first_args` (no persistido) lleva `--resume <id>` al primer arranque; `launch_line` no comprueba que el comando sea `claude`, así que ponlo solo en pestañas/paneles `claude`. Ojo: `Tab { ..tab.clone() }` en `panes.rs`, `restart.rs` y `panes_ops.rs` copiaría `first_args` a otros paneles: limpiarlo tras el primer arranque o al clonar. Si llegan recuperación y `first_args` a la vez, gana `--continue`.
