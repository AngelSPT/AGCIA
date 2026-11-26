# Story 78 — notas Dev para QA (lotes: UI, menú y arrastre)

## Qué cambia
- `tree_view.rs`: `DragRow {root, rel, name, tree: Entity<TreeView>}` + `DragSet {rels}` (`TreeView.drag`, se sobrescribe en cada `begin_drag`); `begin_drag` (fila seleccionada = raíces mínimas; si no, la selección pasa a esa fila, S169); fantasma «N elementos» (`ghost_label`); `drop_admits` (O(k), mismas reglas que `plan_drop_many`) decide si `drag_over` pinta la carpeta; `pending_select: Vec<String>`; `pending_focus`/`delete_pos` (foco tras borrar).
- `ops.rs`: Ctrl+C/X/V y Supr sobre `batch_rels` (= `sel.minimal_roots`; con Esc dejó solo foco, el foco). Un único diálogo de borrado (`delete_prompt_many`) y una sola pregunta de conflictos. `on_done` se parte en `done_ok` / `done_partial` / `done_err`:
  - parcial (`error.code == "partial"`): emite `Moved`/`Deleted` de `job.moves/deletes` menos `failures[].src`, vacía el portapapeles tras cortar (si `completed > 0`), un único aviso (`summary`), detalle extra al log y deja seleccionados los fallidos (`rel_of`).
  - helper antiguo / cancelación: aviso con `summary`.
  - tras borrar bien: foco a la fila que ocupaba el primer borrado (o la anterior) y selección de 1; tras copiar/mover/pegar: selección de los destinos (`produced`) con el mismo tope de 3 s y temporizador de un solo uso.
  - `do_op`: Renombrar y Nuevo archivo/carpeta inertes con ≥ 2 seleccionados (salvo el menú del vacío).
- `menu.rs`: `MenuCtx{on_row, n, roots, can_paste}` (+ `roots`, nº de raíces mínimas, para la etiqueta), etiqueta `Cow<str>` («Eliminar N elementos»). Sin «Abrir» ni «Abrir Claude aquí».
- `term_view.rs`: `drop_rows` usa `d.items(cx)` (N rutas, una línea, sin Intro); tope de 256 (`agm_core::termpaste::cap_drop`, aviso «256 de M rutas insertadas»; también aplica al soltar desde el Explorador).
- OLE: el resolvedor está en `tree_view.rs` (`external_drag_payload`; el backend `vendor/gpui-pre-windows/src/external_drag.rs` ya encolaba `Vec<PathBuf>`; `FileDragPaths` vive en gpui). Ahora entrega N rutas con `to_windows_path`. No hizo falta el plan B.
- Atajos/manual: textos de `tree.copy`/`tree.cut` y manual (selección múltiple, menú, arrastre, terminal).
- Arnés: `bench/dev78-in.ps1` (órdenes nuevas: `mk`, `ls`, `lock`/`unlock`, `cdrag`, `exopen`/`oledrag`/`exls`/`exclose`).

## Pruebas WSL
`cargo test -p agm-core --lib` (478), `-p agm-ui --lib` (85: `drop_admits`, `ghost_label`, menú por `MenuCtx`), `-p agm-theme`, `cargo test` de `termpaste` (`cap_drop`).

## Windows real (agcia release propio, estado/socket `agm-d78-*`, proyecto Windows `agm-d78-files`)
- Ctrl+C de a,b,c + Ctrl+V en carpeta: copias, quedan seleccionados los destinos.
- Ctrl+X/V de 1 elemento a carpeta (el editor abierto sigue la ruta: `Moved`).
- Arrastre de 3 a carpeta: se mueven; fantasma «3 elementos»; con Ctrl al soltar se copian (hash idéntico, origen intacto). Arrastre de una fila no seleccionada: lote de 1 / selección pasa a ella.
- Soltar un elemento del lote sobre otro elemento del lote (una carpeta seleccionada): aviso «No se puede mover una carpeta dentro de sí misma», nada se mueve; soltar en el vacío con todo ya en la raíz: nada.
- Menú sobre fila seleccionada con 3: selección intacta; Renombrar y Nuevo archivo/carpeta deshabilitados; «Eliminar 3 elementos» → un diálogo (3 nombres) → Cancelar no toca nada; Supr + Eliminar: 3 archivos a la papelera (nombres `agm-d78-*` quedan en la Papelera del usuario), el editor del archivo abierto se cierra, el foco pasa a la fila siguiente (selección de 1).
- Arrastre de 3 al terminal bash (WSL): una línea con las 3 rutas entrecomilladas, sin Intro.
- Lote parcial: b.txt abierto sin compartir; mover a,b a una carpeta: a se mueve, aviso único «1 de 2 completados; fallaron: agm-d78-b.txt — … (os error 32)», b queda seleccionado.
- OLE al Explorador (ventana propia `agm-d78-ex`, fuera de la ventana de la app): arrastre de 3 → 3 copias idénticas; arrastre de Ctrl+A (209 elementos incluidas 3 carpetas) → 207 archivos copiados en el Explorador.
- Hallazgo de arnés (no de producto): si la ventana del Explorador se solapa con la de la app, el arrastre sigue siendo interno porque la app tiene la captura del ratón; el OLE solo arranca al salir de la ventana.

## No verificado / para QA
1. HDROP con 1 y 5 elementos y proyectos WSL como UNC (`\\wsl.localhost\…`): no probados (solo proyecto Windows; 3 y 209).
2. Cortar entre proyectos WSL↔Windows con `after_copy` (riesgo 1 de la 77).
3. Comparación `failures[].src` vs `job.moves[].from`: en Windows coinciden con `root.join` (el informe y la selección de fallidos funcionaron); con rutas normalizadas distintas se emitiría `Moved` de más (inocuo).
4. Con Esc (0 resaltados, solo foco) Ctrl+C/Supr actúan sobre el foco.
5. El resaltado de carpeta destino de `drag_over` no se distingue en captura cuando la carpeta ya está seleccionada (mismo color); `drop_admits` está cubierto por test unitario.
6. La papelera del usuario conserva los `agm-d78-*` enviados por la prueba de borrado.
