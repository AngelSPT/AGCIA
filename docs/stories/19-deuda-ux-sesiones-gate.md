# 19 — Deuda UX (1/2): InputGate, cierre de pestaña y modo copia
**Objetivo:** cerrar los defectos de ciclo de vida de entrada y de sesiones tmux heredados del MVP.
**Cubre:** FR-25 (a), (b) y la parte de ciclo de vida de (c) (`INPUT_BLOCKED`); criterio PRD v1 (5).
**Dependencias:** 16 (MVP cerrado). Hito v1-01; puede ir en paralelo con la 18; la 20 va después.
**Alcance — incluye:**
- `InputGate` por ventana (contador en `Rc<Cell>`) con `ModalGuard` cuyo `Drop` libera; sustituye al `static INPUT_BLOCKED`; `TermView` consulta el gate de su ventana (con dos ventanas, un modal en una no enmudece la otra).
- `Command::CloseTab`: el core obtiene las sesiones de todos los paneles de la pestaña y lanza `kill-session` vía `wsl.rs`, registrándolas en un conjunto «en vuelo» que impide reutilizar el nombre hasta confirmar; cerrar la ventana no mata nada. Fallo/timeout se anota en el log y la sesión huérfana se reintenta al arrancar.
- Título de pestaña no derivado del sufijo de `session` cuando hay paneles (`p3` → `p3 #2`) y exclusión del nombre mientras el kill esté en vuelo (backlog 09 #2, #3).
- `mouse_up` a nivel de ventana cierra la selección; si `#{pane_in_mode}`=1 el core ejecuta `tmux send-keys -X cancel` por `wsl.rs` (no teclas al panel).
- Casos nuevos en `tests/wsl_hostile.rs` (nombres de sesión/rutas hostiles en `CloseTab` y en el `cancel`).
**No incluye:** paleta, fuzzy y teclas muertas (story 20); cambios visuales.
**Criterios de aceptación**
- Given una pestaña con 3 paneles, When la cierro, Then `tmux -L agm list-sessions` ya no contiene ninguna de sus sesiones y no quedan procesos `claude`/`bash` huérfanos; cerrar la ventana en cambio las conserva.
- Given una sesión cuyo `kill-session` sigue en vuelo, When abro una pestaña nueva, Then no reutiliza ese nombre.
- Given un arrastre que empieza en un terminal y acaba fuera, When suelto el botón, Then `#{pane_in_mode}` es 0 (4/4 repeticiones).
- Given dos ventanas y un modal abierto en una, When escribo en el terminal de la otra, Then la entrada llega; al cerrar el modal (incluso por error/panic de la vista) el gate se libera.
- Given nombres de sesión o rutas hostiles (`;`, `$()`, comillas, `##`), Then `wsl_hostile` pasa sin ejecutar nada ajeno.
**Cómo verificar:** `scripts/check.sh` (tests unitarios del conjunto en vuelo y del gate); `cargo test --test wsl_hostile`; arnés `bench/` con `test-hooks` para el arrastre 4/4 y el cierre de pestaña (conteo de sesiones antes/después); manual con dos ventanas.
**Notas de arquitectura:** §8.4 (InputGate, cerrar pestaña, selección arrastrada), §5 (seguridad de procesos).
