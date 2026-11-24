# 55 — Archivos siempre en edición y cursor de texto
**Objetivo:** Abrir directamente en modo edición y mostrar el cursor IBeam sobre el texto.
**Cubre:** FR-38, FR-39.
**Dependencias:** 53.
**Paralelizable con:** 52 (cadena Y).
**Archivos a tocar:** `crates/agm-ui/src/{code_view,tabs}.rs`, `crates/agm-ui/src/code_view/editing.rs`, `crates/agm-core/src/{viewer,editor}.rs`
**Alcance — incluye:**
- Abrir en edición si el documento es editable; si no (binario, > 2 MiB, solo lectura, codificación no soportada) solo lectura con banda de motivo.
- Bandera `focus_on_open` (S87): foco al editor solo en aperturas del usuario, nunca al restaurar layout.
- Abrir sin tocar no marca sucio ni pide confirmar al cerrar (no normalizar EOL/BOM).
- `.cursor_text()` en el contenedor de texto; cabecera/gutter/bordes conservan su cursor.
**No incluye:** divisor (57) y wrap (58).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Robo de foco al terminal (S87).
2. Cursor pegajoso con `WM_SETCURSOR` (R24): validar en Windows real con `GetCursorInfo`.

**Criterios de aceptación**
- Given `.rs`, `.md` y `.ps1`, Then se puede teclear al abrir sin otro paso.
- Given un binario o archivo > límite, Then solo lectura con aviso visible.
- Given abrir sin modificar, Then no hay marca de modificado ni confirmación al cerrar.
- Given restaurar layout al arrancar, Then el foco no se mueve al editor.
- Given el ratón sobre el texto, Then `GetCursorInfo` da IBeam; sobre cabecera, divisor y botones no.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.3 (S97, S98), R24.

## 🔗 Relacionado
[[34-edicion-ligera]] · `docs/prd.md` §2c · `docs/architecture.md` §10
