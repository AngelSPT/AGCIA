# 158 — Pegado seguro y rutas relativas: interfaz
**Objetivo:** Cablear la política de la 157: diálogo «Pegar N líneas», Ctrl+V ↔ ^V en aplicaciones de pantalla alterna y rutas soltadas relativas al cwd del panel.
**Cubre:** FR-112 (S336, S337) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/term_view/{input.rs,paste.rs,mod.rs (TermConfig.cwd)},dialog.rs`; `agm-core/src/tmuxscroll.rs` (`ScrollRoute::run(Query)`, `CwdFn`); story 157.
**Dependencias:** 157. **Paralelizable con:** 161.
**Archivos a tocar:** `crates/agm-ui/src/term_view/{input.rs,paste.rs,mod.rs}`, `crates/agm-ui/src/dialog.rs` (si hace falta), `crates/agm-ui/src/settings_view/` (solo la casilla `paste_confirm`).
**No tocar:** `shortcuts.rs`; `tabs/*`; barra de scroll.

**Supuestos**
- `alternate_on` por consulta puntual `TmuxOp::Query` en segundo plano al pulsar Ctrl+V (caché 1 s); mientras responde, la tecla queda consumida; sin helper/tmux ⇒ pega como hoy (S336, R106).
- El cwd de `drop_insert` se pide con `CwdFn` en segundo plano; sin respuesta a tiempo ⇒ raíz del proyecto (S337).

**Criterios de aceptación**
- Given 5 líneas en un shell sin bracketed paste, Then aparece «Pegar 5 líneas»; cancelar no envía nada (AC1).
- Given `vim`, Then Ctrl+V entra en bloque visual (^V a la aplicación); en el shell sigue pegando; Ctrl+Shift+V pega siempre (AC2).
- Given soltar `src/a.rs` con el panel en `src/`, Then se inserta `a.rs`; fuera del cwd, ruta absoluta o relativa al cwd según corresponda (AC3).
- Given 0 consultas a tmux sin pulsar Ctrl+V ni soltar (sin sondeo, AC5).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 156, H2): bajo tmux, `TermMode` BRACKETED_PASTE del emulador exterior no refleja el de la aplicación interna (con `cat` dio `bracketed=true`), así que NO sirve para decidir si un pegado multilínea es seguro. En la 156 se resolvió confirmando siempre la multilínea (`promptins::needs_confirm`). Aplicar el mismo criterio aquí, o consultar el modo real al panel tmux.

> Nota del orquestador (QA 157): usa `termpaste::needs_confirm` (confirma toda multilínea aunque el flag diga bracketed); `needs_confirm_trusting` solo en paneles sin tmux de por medio. Rutas soltadas: `drop_paths_cwd` + `paths_text` (siempre entre comillas simples, sin Intro).
