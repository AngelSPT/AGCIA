# 78 — Multiselección: operaciones en lote, menú y arrastre
**Objetivo:** Conectar la selección (76) con el motor (77): copiar/cortar/pegar/borrar en lote con un diálogo y un aviso agregado, selección de resultados, menú contextual de lote, arrastre de lote con fantasma «N elementos» y soltar en terminal y Explorador.
**Cubre:** FR-59, FR-60, FR-61, FR-62 (informe y selección de fallidos), FR-63 (terminal/Explorador); S169–S172, S174, S180, S182.
**Referencias:** architecture §12.3, §12.4 (menú, `pending_select`), R42, R43, R47; PRD §2e.
**Dependencias:** 76, 77.
**Paralelizable con:** — (ola 2; la 79 es posterior).
**Archivos a tocar:** `crates/agm-ui/src/tree_view/ops.rs`, `crates/agm-ui/src/tree_view/menu.rs`, `crates/agm-ui/src/tree_view.rs` (`DragRow`, `begin_drag`, `drag_over`, `drop_on`, `DragGhost`, `pending_select: Vec`, foco tras borrar), `crates/agm-ui/src/term_view.rs` (`drop_rows` con N), `crates/agm-ui/src/winclip.rs` (solo si el portapapeles de N lo exige), `external_drag` (resolvedor de ruta de arrastre del Explorador, en `crates/agm-ui/src/tree_view.rs` y su módulo asociado), `docs/manual-usuario.md` (menú y arrastre de lote).
**Nota del Architect:** el menú contextual actual NO tiene «Abrir» ni «Abrir Claude aquí»; no añadirlos (fuera de alcance). Solo deben quedar deshabilitados Renombrar y Nuevo archivo/carpeta con varios seleccionados.
**Alcance — incluye:**
- Ctrl+C / Ctrl+X / Ctrl+V y Supr sobre `sel.minimal_roots(rows)`: un `Job` por lote vía `plan_paste`/`plan_delete_many`, un único diálogo (confirmación con recuento y primeros nombres; una pregunta de conflictos), progreso y cancelación existentes; CF_HDROP publica N rutas con `clipboard().set(items, cut)`. Pegar apunta a la carpeta del foco (o la raíz).
- Informe: un único aviso persistente «K de N completados; fallaron: nombre — motivo» (hasta 3 nombres) usando `FsResult.failures`; no revierte; deja seleccionados los fallidos (`rel_of`). Con helper antiguo, «K de N» con `items`.
- `pending_select: Option<String>` → `Vec<String>` (mismo tope de 3 s y temporizador de un solo uso) con los destinos de `produced`; tras borrar, el foco va a la fila que ocupaba el primer borrado (o la anterior) y la selección queda de 1. `Moved`/`Deleted` por elemento cierran o avisan en visores/editores abiertos sin perder cambios (FR-35 AC6).
- Menú: `MenuCtx{on_row, n, can_paste}`, etiqueta `Cow<str>` («Eliminar N elementos»); clic derecho sobre fila seleccionada conserva la selección, sobre otra la reemplaza; con n ≥ 2 activos Copiar/Cortar/Pegar/Eliminar y deshabilitados Renombrar y Nuevo archivo/carpeta.
- Arrastre: `DragRow {root, rel, name, tree: Entity<TreeView>}`; `begin_drag(rel)` fija `drag: Arc<DragSet>` con `minimal_roots` si la fila está seleccionada, o pasa la selección a esa fila si no (S169); `DragGhost` muestra el nombre o «N elementos»; `drag_over` pinta la carpeta solo si `plan_drop_many` la admite; `drop_on` mueve y con Ctrl copia; raíces distintas se rechazan.
- Terminal: `TermView::drop_rows` toma `d.items(cx)`, un `ClipItem` por ruta y `termpaste::posix_paths` → una línea sin Intro; tope de 256 rutas con aviso «N de M insertadas» (S180).
- Explorador (OLE): el resolvedor lee `d.items(cx)` y mapea cada ruta con `to_windows_path` (WSL como `\\wsl.localhost\…`); solo copia. Si el HDROP de N falla en Windows real, se deja fuera, se documenta y Ctrl+C → pegar es la alternativa (R43).
**No incluye:** renombrado masivo, marquesina, abrir varios archivos, «Abrir…» en el menú, mediciones NFR (79).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Arrastre de lote y clic con Ctrl/Mayús en Win32 (R42; **Windows real**): arrastrar sin mover no altera la selección.
2. HDROP de N rutas hacia el Explorador con 1, 5 y 200 elementos, incluidos proyectos WSL como UNC (R43; **Windows real**).
3. `DragRow` con `Entity<TreeView>`: arrastre soltado fuera no deja `drag` colgando ni referencias cíclicas (R47).
4. Selección obsoleta por la propia operación (R46) y archivos abiertos que forman parte del lote.

**Criterios de aceptación**
- Given 3 archivos y 1 carpeta seleccionados, When los arrastro a otra carpeta, Then se mueven (hash idéntico, origen vacío); con Ctrl al soltar se copian; la fantasma muestra «4 elementos» y una fila no seleccionada lleva solo esa (FR-59 AC1; S169).
- Given Ctrl+X de 5 elementos y Ctrl+V en otro proyecto (WSL↔Windows), Then se copian y el origen se borra solo tras copiar bien (FR-59 AC2; FR-63 AC4).
- Given Ctrl+C del lote, When pego en el Explorador, Then quedan copias idénticas de todos (FR-59 AC3).
- Given soltar sobre la carpeta que ya contiene todos o sobre un elemento del lote, Then no hace nada y no se pinta el destino (FR-59 AC4).
- Given un lote con un conflicto, Then una sola pregunta (FR-59 AC5); tras terminar, el árbol muestra el resultado y la selección pasa a los elementos resultantes en destino (FR-59 AC6).
- Given carpeta + 2 hijos seleccionados y Supr, Then el diálogo dice «1 elemento» y no hay error «no existe»; cancelar no toca nada (FR-60 AC1, AC2).
- Given borrar 4 archivos en Windows, Then van a la papelera de una vez; en WSL el aviso es de borrado definitivo (FR-60 AC3; S171).
- Given terminar el borrado, Then el foco pasa a la fila siguiente (o anterior) y la selección queda de 1 (FR-60 AC4).
- Given un archivo abierto en visor/editor que forma parte del lote, Then se cierra o avisa sin perder cambios (FR-60 AC5; FR-35 AC6).
- Given 3 seleccionados y clic derecho en uno, Then la selección queda intacta y Renombrar/Nuevo están deshabilitados; clic derecho en una fila fuera de la selección deja solo esa (FR-61 AC1, AC2).
- Given «Eliminar N elementos» del menú, Then mismo diálogo y resultado que Supr (FR-61 AC3).
- Given mover 5 elementos con 1 bloqueado, Then 4 se mueven, aviso único con 1 fallo y 1 seleccionado (FR-62 AC3).
- Given arrastrar 3 archivos seleccionados a un shell WSL, Then se insertan 3 rutas válidas (`test -e`) en una línea sin ejecutar; carpeta+hijo inserta solo la carpeta; con nombres hostiles no hay inyección (FR-63 AC1, AC2; FR-47 AC3); más de 256 rutas inserta 256 con aviso (S180).
- Given arrastrar la selección al Explorador, Then se copian todos, o queda documentado que se omite si falla en Windows real (S182).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny` y `no_literals`. NUNCA `cargo fmt`.
**Pruebas:** unitarias (menú por `MenuCtx`, `pending_select`, `DragSet`, tope de 256, foco tras borrar); Windows real con e2e de lote (mover/copiar/cortar/borrar, terminal WSL, Explorador con 1/5/200, WSL↔Windows) y limpieza de residuos (CLAUDE.md). QA FOCALIZADO ≤ 40 min (S84): diff + tests de los crates tocados + solo los riesgos no verificados por Dev; SIN mediciones NFR. QA valida contra PRD §2e y architecture §12.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §12.3, §12.4, R42, R43, R46, R47.

## 🔗 Relacionado
[[76-seleccion-modelo-y-gestos]] · [[77-lotes-motor-y-planes]] · [[79-cierre-v1-4-nfr]] · `docs/prd.md` §2e · `docs/architecture.md` §12
