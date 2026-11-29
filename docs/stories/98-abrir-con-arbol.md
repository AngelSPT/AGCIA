# 98 — «Abrir con» en el menú contextual del árbol
**Objetivo:** Clic derecho sobre un archivo del árbol → «Abrir con ▸» con la aplicación predeterminada, las recomendadas de la extensión y «Elegir otra aplicación…» (diálogo nativo de Windows), para proyectos Windows y WSL (UNC), sin bloquear la UI.
**Cubre:** FR-114 · S260–S272.
**Referencias:** architecture §15 (15.1 API, 15.2 piezas, 15.3 hilos); R69–R74; PRD §2k.
**Dependencias:** — (independiente de v1.6; zona `tree_view/menu`).
**Paralelizable con:** cualquiera de 87–96 salvo que toque `tree_view/menu.rs` o `treeops::Op` (no ocurre hoy).
**Archivos a tocar:** `crates/agm-core/src/openwith.rs` (nuevo), `crates/agm-core/src/lib.rs` (solo `mod openwith;`), `crates/agm-core/Cargo.toml` (features `Win32_System_Com`, `Win32_UI_Shell_Common`), `crates/agm-core/src/treeops.rs` (solo añadir `Op::OpenWith`), `crates/agm-ui/src/tree_view/menu.rs` (+ `tree_view/ops.rs` solo si hace falta el despacho).
**No tocar:** `shellopen.rs`, `term_view`, `tabs`, helper, `agm-proto`.
**Alcance — incluye:**
- `openwith` puro: `OpenTarget::from_item` (UNC con `to_windows_path`; rechaza vacía, NUL, no absoluta), `ext_of`, `Handler`, `merge`, `OpenWithError` + `Display`.
- `openwith` Win32 (`cfg(windows)`; en otros SO `Unsupported`): `list_handlers` (`SHAssocEnumHandlers` RECOMMENDED + predeterminada con `AssocQueryStringW`), `invoke` (`SHCreateItemFromParsingName` → `BHID_DataObject` → `IAssocHandler::Invoke`; predeterminada con `ShellExecuteExW` "open" sin parámetros), `choose_other` (`SHOpenWithDialog`, OAIF_EXEC; cancelar no es error). Hilo corto de fondo STA con `ComGuard` por llamada; comprobación `is_file()` previa.
- Menú: `MenuCtx.is_file`; entrada «Abrir con ▸» solo sobre archivos, deshabilitada con ≥ 2 seleccionados; submenú overlay con estados Cargando/Listo/Error, `generation` para descartar, teclado →/←/↑/↓/Enter/Esc, toasts de error por el mecanismo existente; textos por NFR-9, solo tokens de tema.
- Doble clic/Enter siguen abriendo en el visor interno.
**No incluye:** iconos de aplicaciones (S271), carpetas, multiarchivo, `IContextMenu`, gestión de predeterminadas, fuera del árbol.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Inyección/interpretación de nombres (R73): `a b&c%d;e'f.txt`, Unicode, `^`, `!`.
2. COM/hilos (R71) y bloqueo de UI con la distro dormida o el helper caído (R69); resultado obsoleto descartado.
3. UNC `\\wsl.localhost` con aplicaciones reales (R70) y diálogo modal con propietario (R72); cancelar sin toast.
4. **Windows real** obligatorio para `list_handlers`/`invoke`/`choose_other`.

**Criterios de aceptación**
- Given un archivo en el árbol, When clic derecho, Then aparece «Abrir con ▸»; sobre carpeta o vacío no (FR-114 AC1).
- Given `a.txt`, When se abre el submenú, Then lista predeterminada + recomendadas sin duplicados + «Elegir otra aplicación…» (AC1, S265 si no hay asociación → solo la última; AC5).
- Given una recomendada elegida, Then el archivo se abre en ella con proyecto Windows y con proyecto WSL (AC2).
- Given «Elegir otra aplicación…», Then el diálogo nativo muestra el archivo correcto y cancelarlo no da toast (AC3).
- Given 3 archivos seleccionados, Then la entrada está deshabilitada (AC4).
- Given un archivo borrado tras abrir el menú, Then toast sin pánico (AC6); nombre `a b&c%d;e'f.txt` se abre sin interpretación (AC7).
- Given distro apagada o helper caído, Then la UI no se congela y hay toast (AC8); cerrar el menú durante la carga descarta el resultado (AC9).
- Given doble clic/Enter, Then abre el visor interno (AC10); en reposo 0 wakeups extra (AC11); teclado completo (AC12).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8). NUNCA `cargo fmt`.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias puras de `openwith` y de `items()`/descarte por `generation`; manual en Windows con la lista de architecture §15.4. QA FOCALIZADO ≤ 40 min (S84): diff + PRD §2k + architecture §15 + criterios de riesgo sin verificar; sin mediciones de rendimiento. Si no cabe en una sesión corta, dividir en 98 (core) y 99 (UI) sin cambiar contratos (S272).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §15, R69–R74.

## 🔗 Relacionado
[[97-cierre-v1-6-nfr]] · `docs/prd.md` §2k · `docs/architecture.md` §15
