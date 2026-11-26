# Story 76 — notas de Dev para QA

## Qué se hizo
- `agm-core::treesel` (nuevo): `Selection { set, anchor, focus }`, `Mods`, `SelKey`; `click`, `extend`, `move_to`, `select_all`, `clear`, `prune`, `prune_hidden`, `minimal_roots`, `query_set`, `select_only` y `key_action`. 13 tests.
- `TreeModel::paths_present` (una pasada con pila de nombres) + test.
- `TreeView`: `selected` -> `sel: Selection`; `click_row(&Row, Mods, click_count)`; Ctrl+A / Mayús+↑↓ / Esc (≥ 2 limpia, ≤ 1 `ReturnFocus`); F2 inerte con ≥ 2; poda en la rama `last_snap` de `drain` (solo con `sel` no vacía) y en colapsos (`after_toggle`); render (`selection` en cada fila seleccionada, barra de 2 px solo en el foco, `selection_dim` sin foco del árbol).
- Tema: token `SelectionDim` (`selection_dim = 0x28211D`, ~70 % de `bg.surface`→`selection`), añadido al final de `Token::all()`; pares `fg.primary/secondary` sobre él en `PAIRS`; test de distinguibilidad respecto a hover y superficie.
- Registro de atajos: `tree.select_all`, `tree.extend`, `tree.toggle`, `tree.range`, `tree.clear`; manual (tabla de atajos del árbol + viñeta «Selección múltiple»).
- `ops.rs` y `menu.rs`: solo lo mínimo para compilar (`self.selected = …` -> `self.sel.select_only(..)`); en `menu.rs` el clic derecho sobre una fila ya seleccionada solo mueve el foco (conserva la selección), sobre otra la reemplaza.
- Arnés: `bench/dev76-in.ps1` (derivado de `dev74-in.ps1`) con órdenes nuevas `mods <ctrl|shift|ctrl+shift> x y`, `modsdbl`, `modsdrag` y la tecla `f2`.

## Decisiones / puntos a vigilar
1. **Esc con ≥ 2** deja `set` vacío y conserva ancla y foco («0 resaltados y queda solo el foco»). Para que el foco no sea invisible (F2/Supr actúan sobre él) la fila de foco conserva la barra de acento de 2 px aunque no esté resaltada. Con ≤ 1 seleccionado Esc sigue devolviendo el foco (el segundo Esc).
2. **Ctrl+clic para quitar** mueve ancla y foco a la fila pulsada aunque haya quedado deseleccionada (como VS Code); el siguiente Mayús+clic parte de ella.
3. `prune` recibe `query_set()` (selección + ancla + foco) para que el foco no se anule tras Esc cuando sigue existiendo.
4. Tras colapsar: si el foco queda oculto pasa a la carpeta y, si la selección se quedó vacía (y antes no lo estaba), la carpeta pasa a seleccionada.
5. El hover (`bg.raised`) se pinta después que la selección (comportamiento previo): la fila seleccionada bajo el puntero se ve con el fondo del hover y la barra si es la de foco.
6. `selection` (0x2D2520) y `selection_dim` (0x28211D) son parecidos entre sí por diseño (la dim solo debe distinguirse del hover y de la superficie).
7. Con ≥ 2 seleccionados, Ctrl+C/X/V/Supr/Intro siguen actuando sobre el FOCO hasta la story 78.
8. Ctrl+arrastrar una fila suelta = copia (comportamiento previo de FR-35), no es un cambio de selección.
9. No hay arnés de tests de `TreeView` en `agm-ui` (solo `rel_of`): los gestos se verificaron con entrada real en Windows (abajo) y el modelo con tests puros.

## Pruebas
- WSL: `cargo test -p agm-core --lib` (466 ok, incl. `treesel` y `paths_present`), `cargo test -p agm-ui --lib` (82 ok, incl. sincronía manual/registro), `cargo test -p agm-theme` (contraste NFR-8, `no_literals` NFR-9, cobertura de tokens), `cargo clippy` sin avisos nuevos propios.
- Windows real (`agcia.exe` release propio, estado/socket propios `agm-d76-*`, entrada real con comprobación de primer plano y ventana bajo el puntero):
  - Clic + Ctrl+clic ×2 -> 3 filas con `selection` (px `2D2520`), no se abre nada; Ctrl+clic de nuevo -> 2. (`ctrl-clic.png`)
  - Mayús+clic tras Ctrl+clic parte del último ancla (rango c..d sustituye).
  - Ctrl+A -> todas las filas; Esc -> 0 resaltadas, queda la barra de foco, el foco sigue en el árbol (`esc-limpia.png`); segundo Esc devuelve el foco al terminal.
  - Mayús+↓×2 extiende (3 filas); ↑ sin Mayús colapsa a una.
  - Foco en el terminal: selección atenuada `28211D` (`sin-foco-dim.png`); Ctrl+A y Esc en el terminal no cambian el árbol.
  - Doble clic con Ctrl: ignorado (un solo alternado, el editor no cambia de archivo).
  - Mayús+arrastre corto de una fila no seleccionada: la selección no cambia (R42).
  - Borrado externo de 1 de 3 seleccionados (WSL `rm`): desaparece de la selección sin pánico, el resto se conserva.
  - Colapsar con `←` una carpeta con un hijo seleccionado (sin ancestro seleccionado): el hijo sale de la selección, el foco queda en la carpeta.
  - F2 con 2 seleccionados: inerte; con 1: abre el renombrado.
- No verificado en Windows real: ámbito por pestaña con dos pestañas (por diseño: una entidad `TreeView` por pestaña) y `.gitignore` ocultando seleccionados (cubierto por `paths_present`, que lee `entries` ya filtradas).
