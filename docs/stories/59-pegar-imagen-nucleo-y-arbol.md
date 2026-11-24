# 59 — Pegar imagen: lectura DIB→PNG, pathfmt y árbol
**Objetivo:** Leer imágenes del portapapeles de Windows, codificar PNG y pegarlas en el árbol; crear el módulo único de formateo de rutas.
**Cubre:** FR-41 (a), base de FR-47.
**Dependencias:** 52.
**Paralelizable con:** 60 no; con cadena X sí (56/57/58 no tocan winclip).
**Archivos a tocar:** `crates/agm-ui/src/{winclip,tree_view}.rs`, `crates/agm-ui/src/tree_view/ops.rs`, `crates/agm-core/src/{pathfmt(nuevo),treeops}.rs`, `Cargo.toml`
**Alcance — incluye:**
- `winclip.rs`: `PasteContent {Files, Image, Text, None}`; formatos `"PNG"` > `CF_DIBV5` > `CF_DIB`; parser BITMAPINFOHEADER/V5 (24/32 bpp, `BI_RGB`/`BITFIELDS`, top-down, alfa) con vectores sintéticos; codificación con `png` en hilo de fondo; tope 64 MP.
- `agm-core::pathfmt` (`quote_posix`, `quote_windows`, `relativize`) con tests hostiles.
- Árbol: Ctrl+V/«Pegar» con imagen crea `captura-YYYY-MM-DD-HHMMSS.png` (sin sobrescribir, S72) por `fsops` (Windows) o `write_file{create}` del helper (WSL); `CF_HDROP` sigue primero.
- Aviso discreto con portapapeles vacío o formato no soportado.
**No incluye:** terminal/editor (60).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Formatos de recortes reales (R25): Windows real con Win+Shift+S.
2. Licencia/duplicado de `png` (ya en `Cargo.lock`).
3. Helper sin `write_file` ⇒ aviso.

**Criterios de aceptación**
- Given vectores DIB/DIBV5 sintéticos, Then se obtiene un PNG con cabecera y dimensiones correctas (test).
- Given un recorte real, Then Ctrl+V en el árbol crea un PNG válido en la carpeta elegida (WSL y Windows).
- Given nombres hostiles en `pathfmt`, Then no inyectan (test `printf %s`).
- Given portapapeles vacío o no soportado, Then aviso sin bloqueo de entrada.
- Given `cargo deny`, Then pasa.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.5 (S104, S105), R25.

## 🔗 Relacionado
[[48-portapapeles-windows-y-drop-externo]] · `docs/prd.md` §2c · `docs/architecture.md` §10
