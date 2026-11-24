# 51 — Tokens y estilo de botones visibles
**Objetivo:** Que los controles accionables destaquen de las superficies estáticas con un token de «botón» y un helper único.
**Cubre:** FR-44.
**Dependencias:** —.
**Paralelizable con:** 52 (cadena Y).
**Archivos a tocar:** `crates/agm-theme/src/{token,dark,contrast,lib}.rs`, `crates/agm-ui/src/{theme,dialog,term_list,code_view,panel_view,tabs}.rs` (solo regiones de botones)
**Alcance — incluye:**
- Tokens `control.bg/fg/border` + estados `hover/pressed/disabled` en `agm-theme` (`token.rs`, `dark.rs`) y pares en `PAIRS` (`contrast.rs`): fg/bg ≥ 4,5:1, bg/superficie adyacente ≥ 3:1 (o borde ≥ 3:1).
- Helper `th::control_button(...)` en `agm-ui/src/theme.rs` (hitbox ≥ 24×24, foco por teclado visible) y aplicarlo a: cerrar visor, ×, «+», iconos de cabecera del visor, botones de panel, diálogos (`dialog.rs`) y `term_list.rs`.
- Test: relación de luminancia botón/cabecera ≥ 1,3 y trazo ≥ 3:1 (función pura en `agm-theme`).
**No incluye:** cambiar brillo de superficies estáticas; botón de maximizar (lo usa la 56).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Los botones no deben invadir la zona de arrastre de `window_frame` (hit-test de la story 38).
2. Regresión del foco por teclado de botones existentes.

**Criterios de aceptación**
- Given la matriz de contraste, Then incluye y pasa todos los pares `control.*`.
- Given `no_literals`, Then pasa (solo tokens).
- Given una captura de la app, Then «cerrar visor» se distingue de su cabecera (luminancia ≥ 1,3 y borde/trazo ≥ 3:1) — `docs/qa/51/`.
- Given Tab/Shift+Tab, Then cada botón conserva su estado de foco; el hit-test de la barra de título no regresiona.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.4 (S102), §8.1, R27.

## 🔗 Relacionado
[[50-cierre-v1-1-nfr]] · `docs/prd.md` §2c · `docs/architecture.md` §10
