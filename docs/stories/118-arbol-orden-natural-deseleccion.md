# 118 — Árbol: orden natural de números y deseleccionar con clic en el vacío
**Objetivo:** (1) El árbol ordena los nombres con «orden natural»: `9-a` < `10-a` < `100-a` (hoy `100-…` sale entre `10-…` y `11-…`, ver `captura-2026-11-29-185224.png`). (2) Un clic izquierdo en el espacio vacío del panel del árbol (debajo de las filas) vacía la selección, de modo que Ctrl+V (y Ctrl+N/«nuevo») actúan sobre la raíz del proyecto.
**Cubre:** petición directa del usuario 2026-11-29 (ajuste de FR-33 orden y FR-61/62 selección). Supuestos abajo.
**Referencias:** architecture §9.5 (orden único, S66); `crates/agm-tree/src/order.rs`; `crates/agm-ui/src/tree_view.rs` (zona `arbol-zona`, ~l.1082) y `tree_view/ops.rs::do_op`.
**Dependencias:** ninguna. **Paralelizable con:** 97 (no toca código de 97; ver regla de Windows abajo).
**Archivos a tocar:** `crates/agm-tree/src/order.rs` (+ tests), `crates/agm-ui/src/tree_view.rs`, `tree_view/ops.rs` solo si Pegar/Nuevo sin selección no cae ya en la raíz; `docs/manual-usuario.md` (una línea en la sección del árbol).
**No tocar:** `agm-proto` (sin cambio de protocolo), `term_view`, `tabs`.

**Supuestos**
- S291: orden natural = carpetas antes que archivos; luego se comparan trozos: los tramos de dígitos ASCII por valor numérico (sin ceros a la izquierda; si iguala, el de menos ceros a la izquierda primero, p. ej. `8` < `08`), el resto sin distinguir mayúsculas (como hoy); desempate final por bytes. Debe seguir siendo un orden total (el test `cmp_antisimetrico_y_transitivo` se amplía con casos de dígitos, ceros a la izquierda y números > u64).
- S292: el mismo comparador lo usan helper, listado local, refrescos incrementales y la reordenación defensiva tras `TreeDone`; con un helper antiguo la UI reordena igual (no obliga a reinstalar, aunque se reinstalará al cerrar el ciclo).
- S293: clic izquierdo en el vacío = selección vacía y foco `None`, el árbol conserva el foco de teclado (para que Ctrl+V llegue). No cierra carpetas ni cambia el scroll. Clic sobre una fila sigue igual (no debe propagarse al vacío y deseleccionar).

**Criterios de aceptación**
- Given archivos `08-a`, `09-a`, `10-a`, `11-a`, `99-a`, `100-a`, `117-a`, When se lista, Then aparecen en ese orden; `a2` < `a10` < `A11`; carpetas siguen antes que archivos.
- Given un refresco incremental que crea `101-x` en una carpeta ya ordenada, Then se inserta en su posición natural.
- Given un archivo seleccionado, When clic izquierdo en el vacío bajo las filas, Then no queda ninguna fila seleccionada.
- Given selección vacía tras ese clic y algo copiado en el portapapeles del árbol (o archivos del Explorador), When Ctrl+V, Then se pega en la raíz del proyecto.
- Given clic izquierdo sobre una fila, Then la selección es esa fila (sin regresión); clic derecho en el vacío sigue abriendo el menú de la raíz.
- `scripts/check.sh` verde.
