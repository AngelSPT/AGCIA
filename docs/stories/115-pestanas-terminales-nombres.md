# 115 — Pestanas terminales nombres
**Objetivo:** Renombrar y colorear pestañas de proyecto y renombrar/renumerar terminales, persistido en el estado.
**Cubre:** FR-91 · S222.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 100, 103.
**Paralelizable con:** 108.
**Archivos a tocar:** `agm-core/src/{model,state}.rs` (`TabState.name/color`, `PaneState.label/num`, `serde(default)`), `agm-ui/src/tabs/{render,menus,keys}.rs`, `agm-theme` (token `tab_colors[8]` por tema), `agm-core/src/shortcuts.rs` (F2).
**No tocar:** `tmux`/sesiones (la etiqueta no toca la sesión, S222), `settings_view`.
**Alcance — incluye:**
- Renombrar por doble clic/F2/menú; color = índice en `theme.tab_colors` (8 tokens por tema, con contraste NFR-8 verificado en los 3).
- Renombrar y renumerar terminales («bash 1 | bash 3»); todo en `state.json` con `serde(default)` (estados antiguos cargan igual).
- Edición en línea sin temporizadores; Esc cancela.
**No incluye:** No incluye: renombrar sesiones tmux, iconos por pestaña, el texto del manual (116).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Estado antiguo/nuevo incompatible (probar carga cruzada).
2. Contraste del color de pestaña en 3 temas (R78).
3. Renumerar no debe alterar la sesión subyacente.

**Criterios de aceptación**
- Given renombrar y reiniciar, Then se conservan nombre y color (AC1).
- Given cada color en los 3 temas, Then cumple contraste (AC2).
- Given renumerar un terminal, Then la sesión tmux no cambia (AC3).
- Given un `state.json` de v1.6, Then carga sin pérdida.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias de serde/migración y de contraste; manual en Windows. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-91.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
