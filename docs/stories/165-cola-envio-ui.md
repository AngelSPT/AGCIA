# 165 — Cola de prompts y envío a varias sesiones: interfaz
**Objetivo:** Casillas y «Enviar a…» (`Ctrl+Shift+Q`) en el panel de sesiones con confirmación y recuento, editor de cola por sesión (pausa, reordenar, borrar) y entrega al panel correcto.
**Cubre:** FR-107 (S329, S330) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/{panel_view.rs,tabs/*,term_view/paste.rs (paste_text/write)}`; `agm-core/src/{panel_driver.rs (PanelStatus),promptq.rs}`; story 30 (emparejado pid/cwd); stories 154, 164.
**Dependencias:** 154, 164. **Paralelizable con:** —.
**Archivos a tocar:** `crates/agm-ui/src/{panel_view.rs,tabs/*}`, `crates/agm-core/src/file_menu.rs`.
**No tocar:** `promptq.rs` (164); `shortcuts.rs`; `claude -p`/Agent SDK (§6): nunca.

**Supuestos**
- La entrega escribe en el `TermView` del panel de la sesión (bracketed paste si procede + `\r`), emparejado por pid/cwd, **revalidando** el estado inmediatamente antes (R104).
- Sin hooks instalados (`PanelStatus`) la cola queda deshabilitada con aviso y botón «Instalar hooks» (FR-87).

**Criterios de aceptación**
- Given «Enviar a…» con 3 de 5 sesiones marcadas, Then pide confirmación con el recuento y entrega solo a esas 3 en estado `Done` (AC1).
- Given una sesión `Working`, Then no recibe hasta quedar libre y su prompt queda en cola (AC2).
- Given cola de 3 prompts, Then se ejecutan en orden y se detienen al pausar (AC3); cerrar la sesión pregunta si conservar la cola (AC4).
- Given sin hooks, Then aviso y cola deshabilitada (AC5).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
