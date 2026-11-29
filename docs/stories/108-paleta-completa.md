# 108 — Paleta completa
**Objetivo:** La paleta lista todos los comandos del registro con su atajo, filtro difuso sin `>` y modos por prefijo; incluye «Tema: …».
**Cubre:** FR-85 · S217.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 100, 106.
**Paralelizable con:** 115.
**Archivos a tocar:** `agm-core/src/file_menu.rs` (`commands`, `filter`), `agm-ui/src/palette.rs`, `agm-core/src/shortcuts.rs` (solo lectura).
**No tocar:** `settings_view`, `tabs/keys.rs` salvo despacho de `Cmd::Action`.
**Alcance — incluye:**
- Generar `CmdItem` desde `shortcuts` (cada entrada con acción → `Cmd::Action(id)`) más los comandos de proyecto actuales; `enabled(ctx)` por comando (deshabilitado visible).
- Puntuación difusa pura; Ctrl+Shift+P abre comandos sin `>`; `Ctrl+P` = archivos; prefijos `>` comandos y `:` línea (si existe).
- Comandos «Tema: Oscuro/Claro/VS Code» que llaman a `set_theme` + `save_setting`.
**No incluye:** No incluye: comandos de v1.8/v1.9 (se añaden al registro cuando existan).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Ejecutar acciones sin contexto (R88).
2. Abrir y filtrar < 50 ms con 200 comandos.

**Criterios de aceptación**
- Given el registro, Then cada entrada con acción es ejecutable desde la paleta (test que lo recorre, AC1).
- Given «tema», Then ofrece los 3 temas (AC2).
- Given un comando de contexto no disponible, Then aparece deshabilitado (AC3).
- Given 200 comandos, Then abrir y filtrar < 50 ms (AC4, test puro de `filter`).
- Given `Ctrl+P`, Then sigue abriendo archivos.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias de generación/filtro/`enabled`. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-85.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
