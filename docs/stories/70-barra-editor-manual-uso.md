# 70 — Barra de desplazamiento: editor, manual, uso de IA y Panel
**Objetivo:** Adoptar la barra de la story 69 en el visor/editor (lectura y edición, con y sin ajuste de línea) y, por coste mínimo, en el manual, la vista de uso de IA y el Panel.
**Cubre:** FR-53 (y S141/S153 para vistas extra).
**Referencias:** architecture §11.2 (editor/visor y vistas extra), R35; S141, S142, S153.
**Dependencias:** 69.
**Paralelizable con:** 73 (ola 2; `code_view.rs` frente a `agm-core::imgview`, sin solape).
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/editing.rs`, `crates/agm-ui/src/usage_view.rs`, `crates/agm-ui/src/panel_view.rs`
**Alcance — incluye:**
- Adaptador de `CodeView::scroll` en lectura (`code_view.rs`) y en edición (`editing.rs`); la `uniform_list` ya itera filas visuales del `WrapMap`, así que el contenido envuelto cuenta sin cálculo extra. Arrastrar solo llama a `set_offset`; `top_anchor` se invalida igual que con la rueda.
- El manual (`CodeView::new_static`) la hereda; vista de uso (`ScrollHandle` existente) y Panel (se añade `track_scroll`) usan el adaptador de `ScrollHandle`.
**No incluye:** barra horizontal (S142); marcas de cursor/selección (S142/S143); paleta, menús y desplegables; modo imagen (74).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Que arrastrar el pulgar no mueva cursor ni selección y no robe el foco del editor (FR-53 AC3).
2. Solape con cabecera git (story 62), banda de recarga (story 68) y cursor IBeam (story 55/FR-39).
3. Recalculo correcto al activar/desactivar el ajuste de línea (story 58) y al redimensionar (divisor, story 57).

**Criterios de aceptación**
- Given un archivo largo, Then hay barra; uno corto, ninguna (FR-53 AC1); sin hueco reservado.
- Given activar/desactivar el ajuste de línea o redimensionar la ventana/el divisor, Then pulgar y visibilidad se recalculan (FR-53 AC2).
- Given mover el cursor con teclado, buscar o ir a línea, Then el pulgar se actualiza; arrastrarlo no mueve cursor ni selección (FR-53 AC3).
- Given edición automática (story 55: abrir = editable) y vista previa con clic simple (S132), Then la barra funciona igual en ambos modos y no cambia el comportamiento de abrir.
- Given recarga externa (story 68) y decoración git (story 62), Then la banda y la cabecera quedan fuera de la barra y sin solape (FR-53 AC4); la recarga conserva el desplazamiento como hoy.
- Given el manual, la vista de uso de IA y el Panel con contenido largo, Then muestran barra funcional; con contenido corto, ninguna.
- Given seleccionar texto arrastrando hasta el borde derecho, Then la selección sigue su curso y no mueve la barra; el cursor IBeam no cambia fuera de la franja.
- Given cualquier color o medida nueva, Then sale de tokens de `agm-theme` (test `no_literals` y pares de contraste en verde, sin literales de color en `agm-ui`).
- Given la barra en reposo (atenuada o oculta), Then 0 wakeups, 0 temporizadores vivos y ningún fotograma pedido (test con `motion::wakeups()`); el fundido es de disparo único (S148).
- Given la barra visible junto a un divisor (story 57), Then el divisor gana en su zona de agarre y arrastrarlo sigue funcionando (S149).
- Given arrastrar un archivo del árbol a una terminal (story 61) o seleccionar texto junto al borde derecho, Then la barra no se mueve y el arrastre/selección no cambian.
- Given Windows real, Then se verifica con ratón real en un archivo de varios miles de líneas con wrap activo e inactivo, en WSL y en Windows.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.2, S153.

## 🔗 Relacionado
[[69-barra-nucleo-y-arbol]] · [[55-editor-siempre-edicion-e-ibeam]] · [[58-soft-wrap-editor]] · [[68-recarga-externa-editor]] · `docs/prd.md` §2d · `docs/architecture.md` §11
