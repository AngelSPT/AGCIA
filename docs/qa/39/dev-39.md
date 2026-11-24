# Story 39 — evidencias del Dev (consola de wsl.exe, insignia, orden del árbol; FR-32/31/33, S65–S67)

Rama `worktree-agent-a39600c398833387c`, commits `dev(39): …` (uno por defecto, en el orden de la story: FR-32 → FR-31 → FR-33) más el commit de evidencias. Base de comparación = `a53b101` (master).
Entorno: Windows 11, 1 monitor 1920×1080 al 100 %, copia de compilación `C:\Users\angel\dev\agm-dev39` (borrada al final, con `target\`), builds `--release --features test-hooks` de base y nuevo, helper aislado en `/tmp/dev39/agm-helper`, estado/socket propios (`dev39t`, `dev39c`). Host con otras tareas en marcha (carga CPU 4–20 %); ventana de la app sin primer plano (`otra-ventana-delante`).

## Cambios
- **FR-32** `agm_git::proc::command(program) -> Command` (`crates/agm-git/src/proc.rs`; `CREATE_NO_WINDOW` en Windows, `Command::new` en Linux). Usado por `HelperClient::spawn_with` (arranque y reenganche), `wsl::exec_command`, `agm_git::exec`/`status_with`/`show_prefix`, `taskkill` de `kill_tree`, y en el helper (Linux) `claude agents` y `claude --version`. `exec` ya no pone el flag por su cuenta: quien construye el `Command` lo hace con `proc::command`. Test: `agm-core/tests/no_console_window.rs` falla ante cualquier `Command::new(` en `crates/*/src` (excluye el código desde `#[cfg(test)]` y los comentarios) que no esté en `console-allow.txt` (excepciones por línea con motivo; vacío). Probado con un test unitario del detector.
- **FR-31** `panel_view.rs`: nombre `flex_none` + `max_w_full` + elipsis; la insignia cede (`flex_shrink`, `min_w(widths.badge_min = 48)`, `max_w(widths.badge_max = 200)`, `overflow_hidden/whitespace_nowrap/text_ellipsis`), con tooltip del texto completo (GPUI `.tooltip`, solo con el ratón encima: sin temporizadores en reposo). Etiqueta cortada a 200 caracteres en origen (`Badge::label`, con test). Tokens nuevos `widths.badge_min/badge_max` en `agm-theme`.
- **FR-33** `agm_tree::cmp_entry` (carpetas primero, minúsculas Unicode sin asignar, desempate por bytes) y `agm_tree::order(&mut Vec<TreeEntry>)` (reconstruye la jerarquía por profundidades, ordena hermanos, reaplana; no-op de una pasada si ya está ordenado). `walker` ya no ordena. Aplicado en `agm-helper::tree::walk_tree`, `agm-core::tree::list_local`/`list_children` (⇒ `splice_dir`) y, defensivamente, tras `TreeDone` en el hilo del árbol. `agm-tree` gana la dependencia `agm-proto` (hoja).

## Verificado
| Qué | Cómo | Resultado |
|---|---|---|
| `scripts/check.sh` completo (`AGM_WIN_DST` propio) | build Windows, tests WSL helper/proto/tree/core (`--include-ignored`), agm-theme (contraste NFR-8 y `no_literals` NFR-9), 0 dependencias, sin gpui en core, `cargo deny` | OK |
| Tests Windows (`cargo.exe test`) | `agm-git`, `agm-tree`, `agm-ui`, `agm-theme`, `agm-core --test tree_order_prop --test no_console_window --test wsl_hostile` | OK (wsl_hostile 11/11, 63 s: cubre `spawn_with("wsl.exe")` con helper real: stdin/stdout/stderr intactos) |
| Test de propiedad FR-33 | `agm-core/tests/tree_order_prop.rs`: xorshift con 4 semillas × 150 operaciones (crear/borrar/renombrar con mayúsculas, ñ, espacios, `.gitignore`); tras cada operación `splice_dir` de las carpetas sucias == `list_local` y `order` no cambia nada | OK en WSL y Windows |
| Comparador | `agm-tree/src/order.rs`: ejemplo del PRD (`.git, A, B, z, a.rs, b.txt`), ñ/Ñ/espacios, jerarquía, idempotencia, antisimetría y transitividad | OK |
| Sin ventana de consola (`bench/noconsole.ps1`, 30 s, escenario `killhelper`: se mata el helper aislado a los 8 s) | muestreo cada ~25 ms de ventanas visibles nuevas; atribución por `ppid` del `wsl.exe` dueño de la ventana | **nuevo: 0 ventanas de la app** (3 `wsl.exe` hijos de la app, ninguno con ventana); **base (a53b101): 1 ventana de consola `wsl.exe` del helper a 0,75 s** (control positivo del harness). JSON en `docs/qa/39/noconsole-*.json` |
| Capturas (`bench/cap39.ps1`) | `docs/qa/39/01-panel-ancho-normal.png`, `02-panel-ancho-minimo.png`, `03-arbol-orden.png` | La tarjeta «qa» muestra el nombre completo y la insignia «implementacion · qa (instalada; a…» terminada en «…» sin desbordar; la de «corto» muestra su insignia entera. El árbol sale `.hid, A, B, z, .gitignore, a.rs, b.txt` |

## Rendimiento (base = a53b101, new = rama; ambos release + test-hooks, alternados, estado de prueba, `bench/gate36.ps1`)
| NFR | base | new | Δ |
|---|---|---|---|
| NFR-2 `--bench latency` n=200 ×3, app p50 | 0,973 / 1,128 / 1,364 ms (media 1,155) | 1,112 / 1,114 / 1,202 ms (media 1,143) | −0,01 ms (límite < 10 ms; sin empeorar > 1 ms) |
| NFR-2 app p95 | 4,29 / 6,62 / 8,36 | 6,44 / 5,57 / 6,59 | ruido (hay otras cargas) |
| NFR-1 arranque templado ×3 rondas × 10, ventana p50 | 292,1 / 311,2 / 328,0 (media 310,4) | 302,3 / 300,4 / 310,3 (media 304,3) | −6 ms (≤ +5: sin regresión) |
| NFR-1 `warm_ready` p50 | 323,0 / 333,7 / 343,8 (media 333,5) | 320,7 / 316,7 / 335,5 (media 324,3) | −9 ms |
| NFR-6 idle 5 min ×3 (1 terminal `bash --no-tmux`, % de un núcleo) | 0,042 / 0,057 / 0,135 (media 0,078) | 0,063 / 0,068 / 0,042 (media 0,057) | −0,02 puntos (< 1 %; límite +0,1) |
| Listado del helper WSL sobre 21 042 entradas (`agm-helper --list`, mediana de 15, caché caliente, alternados ×3) | 14,5 / 14,8 / 14,9 ms | 16,0 / 16,1 / 16,6 ms | **+1,4 ms (≈ +9–11 % del recorrido puro)**: es el coste de `order` (el walker ya no ordena). Contra los ≈ 199 ms de extremo a extremo con `wsl.exe` de la story 13 es < 1 % (R16 no obliga al plan B, pero ver «Observaciones») |
| Refresco incremental (`splice_dir`) | — | — | Sin medir aparte: `list_children` ordena un solo directorio y reutiliza los tramos; el test de propiedad lo ejecuta ~600 veces en 3 s |

Los JSON están en `docs/qa/39/bench/`.

## No verificado / límites
- **Reenganche tras `wsl --shutdown`**: no se automatiza ni se ejecutó (mataría las sesiones WSL de todo el equipo, incluidas las de otros agentes). El tras-kill-del-helper tampoco quedó observado como segundo lanzamiento del helper en las pruebas con la app quieta (el reenganche es perezoso: hace falta actividad del árbol); la garantía es estructural: hay un único punto de spawn (`proc::command`) y el test de grep. A confirmar por QA con interacción real o con `wsl --shutdown` a mano mirando la pantalla.
- **Tooltip**: implementado con `.tooltip` de GPUI (como en las pestañas); sin captura (PrintWindow no activa el hover) ni comprobación de `wakeups=0` con `AGM_STATS=1` con Panel visible. Riesgo bajo: solo existe con el ratón encima.
- **NFR-1 absoluto**: la media de 304–310 ms de esta sesión supera 300 ms, pero el binario base da lo mismo (310 ms): host cargado por otras tareas (QA 37 midió 170 ms en reposo). Lo exigible aquí (sin regresión > 5 ms) se cumple; la cifra absoluta debe repetirse con el equipo libre. NFR-2 absoluto con la ventana SIN primer plano (cifra buena por el parche de vsync de la 36, pero no es la condición del criterio).
- **NFR-6 con 6 `claude` reales**: se usó la configuración de la story 38 (1 terminal `bash --no-tmux`), no 6 `claude` (gastaría cuota y tocaría sesiones reales).
- `cargo clippy` no se ejecutó (`check.sh` no lo incluye; la deuda previa de QA 38 D3 sigue).
- El `taskkill` de `kill_tree` (Windows) cubierto por el test de grep, no ejercitado por ninguna prueba que lo dispare.

## Observaciones
- `walker` sin orden cambia qué carpetas entran si `watch.rs` supera su tope de directorios vigilados (`take(max+1)`): antes eran las primeras por nombre, ahora las del orden del sistema de archivos. Solo afecta a árboles por encima del tope (donde ya se degrada).
- Si QA considera +1,4 ms (≈10 %) del listado puro un riesgo, el plan B (R16) es ordenar por directorio durante el streaming; no hizo falta con las cifras extremo a extremo.
- Scripts nuevos: `bench/noconsole.ps1` (los `wsl.exe` del propio script se lanzan con `CreateNoWindow` para no confundirse con los de la app), `bench/cap39.ps1` + `bench/cap39.sh`.
