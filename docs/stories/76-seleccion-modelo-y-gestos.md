# 76 — Multiselección: modelo puro y gestos del árbol
**Objetivo:** Que el árbol admita selección múltiple como VS Code: modelo puro en `agm-core::treesel` y gestos (Ctrl/Mayús+clic, Ctrl+A, Mayús+flechas, Esc), resaltado, poda en recargas y colapsos y ámbito por pestaña. Sin operaciones en lote (las trae la 78): con varios seleccionados, F2 es inerte y el resto de acciones siguen actuando sobre el foco hasta la 78.
**Cubre:** FR-58, FR-62 (poda), FR-63 (ámbito); S166–S168, S173–S175, S177, S178, S182.
**Referencias:** architecture §12.1, §12.2, §12.5, R42, R46; PRD §2e.
**Dependencias:** —
**Paralelizable con:** 77 (archivos distintos, ver abajo).
**Archivos a tocar (exclusivos de esta story):** `crates/agm-core/src/treesel.rs` (nuevo), `crates/agm-core/src/lib.rs` (solo `pub mod treesel;`), `crates/agm-core/src/tree.rs` (`TreeModel::paths_present`), `crates/agm-core/src/shortcuts.rs`, `crates/agm-theme/src/lib.rs` y `crates/agm-theme/src/contrast.rs` (token `selection_dim` y `PAIRS`), `crates/agm-ui/src/tree_view.rs` (`sel: Selection`, `click_row`, teclas, `render_row`, poda/colapso), `docs/manual-usuario.md` (solo la sección de atajos del árbol necesaria para el test de sincronía).
**No tocar (son de la 77):** `crates/agm-proto/*`, `crates/agm-fsops/*`, `crates/agm-helper/*`, `crates/agm-core/src/treeops.rs` y `treeops/`, `crates/agm-core/src/fsops.rs`.
**Conflictos previstos con la 78:** la 78 toca después `tree_view.rs`/`tree_view/ops.rs`/`menu.rs`; esta story no modifica `ops.rs` ni `menu.rs` salvo lo mínimo para compilar (`selected()` = foco).
**Alcance — incluye:**
- `agm-core::treesel`: `Selection { set, anchor, focus }` con rutas relativas (`Row.path`); `click(rows, path, Mods)` (simple = única; Ctrl = alternar y mover ancla/foco; Mayús = rango ancla→clic sustituyendo; Ctrl+Mayús = rango añadido), `extend(rows, delta)`, `move_to(rows, delta)`, `select_all` (sin la raíz), `clear` (deja foco), `prune(present)`, `prune_hidden(rows)`, `minimal_roots(rows)` (orden visual, regla del ancestro S170) y `key_action(key, ctrl, shift, alt, platform, tree_focused, editing) -> Option<SelKey>` con las guardas de `treeops::tree_key_action`.
- `TreeModel::paths_present(&HashSet<String>)`: una sola pasada sobre `entries` con pila de nombres (patrón de `file_paths`).
- `TreeView`: `selected: Option<String>` pasa a `sel: Selection`; `selected()` = `sel.focus` (F2, Intro, flechas, `reveal`/`select_rel` fijan selección única). `activate()` se parte en `click_row(&Row, Mods, click_count)`: con Ctrl o Mayús solo cambia la selección (sin `OpenFile`/`PreviewFile`, sin expandir/colapsar, `click_count >= 2` ignorado); sin modificadores, camino actual y colapso a una.
- Esc: con ≥ 2 seleccionados limpia a solo el foco; con ≤ 1 conserva `ReturnFocus` (FR-35, S177). Ctrl+A y Esc solo con el foco en el árbol y sin entrada de nombre.
- Render: filas seleccionadas con `selection`, barra de acento de 2 px solo en la de foco; sin foco del árbol, token nuevo `selection_dim` (mezcla de `bg.surface` y `selection` con `motion::mix`) añadido a `PAIRS` (texto ≥ 4,5:1 y distinguible del hover). Sin literales (NFR-9).
- Poda: en la rama `last_snap` de `drain`, solo si `sel` no está vacía, `paths_present` + `prune` (ancla y foco se anulan si desaparecen); al colapsar (`toggle`/`←`) `prune_hidden` y el foco pasa a la carpeta.
- Registro `agm-core::shortcuts`: `tree.select_all` (Ctrl+A), `tree.extend` (Mayús+↑/↓), `tree.toggle` (Ctrl+clic), `tree.range` (Mayús+clic), `tree.clear` (Esc), documentados en el manual.
**No incluye:** operaciones en lote, arrastre de lote, menú de lote, `pending_select` múltiple (78); mediciones NFR (79); marquesina, búsqueda al escribir, persistir la selección.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Ctrl+clic con `on_click`/`on_drag` en Win32: el clic dispara al soltar; un arrastre sin mover no debe cambiar la selección (R42; **Windows real**).
2. Estado obsoleto tras recarga, `.gitignore` o colapso (R46).
3. Con 1 elemento todo se comporta exactamente como antes (sin regresión de FR-35).
4. Ctrl+A/Esc con foco en terminal o editor no tocan el árbol.

**Criterios de aceptación**
- Given el modelo puro en `agm-core` (sin UI), Then los tests cubren las 8 combinaciones de gestos (simple/Ctrl/Mayús/Ctrl+Mayús × con y sin ancla), rangos invertidos, ancla tras Ctrl+clic, `extend`/`move_to`, `select_all` sin raíz, `clear`, `prune`, `prune_hidden` y `minimal_roots` en orden visual (FR-58 AC1; S166/S167/S170).
- Given 3 archivos con Ctrl+clic, Then 3 filas resaltadas; Ctrl+clic de nuevo en uno → 2 (FR-58 AC2).
- Given Mayús+clic tras un Ctrl+clic, Then el rango parte del último ancla (FR-58 AC3).
- Given una selección múltiple, When pulso Esc con el foco en el árbol, Then 0 resaltados y queda solo el foco; con ≤ 1 seleccionado Esc devuelve el foco al terminal como hoy (FR-58 AC4; S177).
- Given Ctrl+clic o Mayús+clic, Then no se emite `OpenFile`/`PreviewFile` ni se expande/colapsa carpeta; el doble clic con modificador se ignora (FR-58 AC5; S168).
- Given el foco en terminal o editor, When pulso Ctrl+A o Esc, Then el árbol no cambia (test de foco, FR-58 AC6; FR-35 AC5).
- Given Mayús+↑/↓, Then extiende desde el ancla; ↑/↓ sin Mayús colapsan a una (FR-58).
- Given varios seleccionados, Then F2 no hace nada y no falla (FR-61 AC4).
- Given borrar externamente 2 de 5 seleccionados, Then tras el refresco quedan 3 y el resto desaparece sin pánico (FR-62 AC1); given un `.gitignore` que oculta elementos seleccionados, Then se podan (FR-62 AC5).
- Given colapsar una carpeta con hijos seleccionados, Then se deseleccionan los ocultos sin ancestro seleccionado y el foco pasa a la carpeta (FR-62 AC2).
- Given cambiar de pestaña y volver, Then la selección de cada una se conserva y no cruza proyectos (FR-63 AC3; S174).
- Given el foco fuera del árbol, Then la selección se ve atenuada con `selection_dim`; `agm-theme` pasa los pares de contraste (NFR-8) y `no_literals` (NFR-9).
- Given `agm-core::shortcuts`, Then incluye los 5 atajos nuevos y el test de sincronía con el manual pasa (S113/S129).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny` y `no_literals`. NUNCA `cargo fmt`.
**Pruebas:** unitarias en `agm-core` (`treesel`, `paths_present`, `shortcuts`) y `agm-theme` (contraste); tests de `TreeView` donde ya existan harnesses. Windows real (checklist breve, sin NFR): Ctrl+clic, Mayús+clic, Ctrl+A, Esc, arrastre sin mover, recarga externa; limpiar residuos de Windows (CLAUDE.md). QA FOCALIZADO ≤ 40 min (S84): diff + tests de los crates tocados + solo los riesgos no verificados por Dev; SIN mediciones NFR. QA valida contra PRD §2e y architecture §12.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §12.1, §12.2, §12.5, R42, R46.

## 🔗 Relacionado
[[77-lotes-motor-y-planes]] · [[78-lotes-ui-menu-arrastre]] · [[79-cierre-v1-4-nfr]] · `docs/prd.md` §2e · `docs/architecture.md` §12
