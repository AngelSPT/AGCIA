# 39 — Bugs: consola wsl.exe, insignia truncada, orden del árbol (S65–S67)
**Objetivo:** cerrar los tres defectos baratos de v1.1, empezando por la consola de `wsl.exe` que reaparece (prioridad del usuario). Story corta: si el tiempo aprieta, el orden de entrega es FR-32 → FR-31 → FR-33, con un commit por defecto.
**Cubre:** FR-32, FR-31, FR-33, NFR-1, NFR-2, NFR-6; S65, S66, S67; R16.
**Dependencias:** ninguna (arranca en paralelo con 40). Las 43 y 47 dependen de ella (no tocar `panel_view.rs`/`agm-tree` en paralelo).
**Alcance — incluye:**
- **FR-32:** `agm_git::proc::command(program) -> Command` (`CREATE_NO_WINDOW` 0x0800_0000 en Windows) usado en `helper_client.rs::spawn_with`, `wsl.rs::exec_command`, `agm-git` (`exec`/`status_with`/`show_prefix`) y `taskkill` de `kill_tree`; test `agm-core/tests/no_console_window.rs` (grep de `Command::new(` fuera de `proc.rs`, excepciones por línea en `console-allow.txt` con motivo); `bench/noconsole.ps1` (ventanas `conhost`/`wsl.exe` durante 30 s).
- **FR-31:** insignia de `panel_view.rs` con `min_w/max_w` (tokens `widths.badge_min/max`), elipsis y tooltip con el texto completo (etiqueta cortada a 200 caracteres en origen); el nombre del proyecto manda (`flex_none`, elipsis propia solo si él solo no cabe).
- **FR-33:** `agm_tree::cmp_entry` + `agm_tree::order` (carpetas primero, insensible a mayúsculas, desempate binario); `walker` deja de ordenar; aplicado en `agm-helper::tree::walk_tree`, `list_local`/`list_children` y, defensivamente, tras `TreeDone` en el árbol WSL; test de propiedad (xorshift con semilla) incremental == completo.
**No incluye:** cambios de modelo de datos, orden natural numérico (S61), ConPTY/`CreateProcessW` (no se toca), inserción manual en el árbol.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Auditar TODOS los `Command`/spawn, no solo `spawn_with`; sin regresión de stdin/stdout/stderr del helper ni de ConPTY.
2. Reenganche tras matar el helper y tras `wsl --shutdown` también sin ventana.
3. Tooltip solo con el ratón encima; sin temporizadores en reposo (`AGM_STATS=1` con Panel visible ⇒ `wakeups=0`; si no se puede, solo elipsis).
4. Ordenar tras el listado puede retrasar el primer lote WSL (R16): medir; plan B ordenar por directorio en streaming. Un helper antiguo no obliga a reinstalar.
5. Nombres con ñ, espacios, mayúsculas y `.git`/`.gitignore` en el orden.

**Criterios de aceptación**
- Given arranque en frío, reenganche tras matar el helper y tras `wsl --shutdown`, Then `noconsole.ps1` cuenta 0 ventanas de consola en 30 s; Given un `Command::new` nuevo sin el flag, Then el test de grep falla.
- Given la feature «qa (instalada; aceptación v3.12 pendiente del usuario) (planificación v3.12 completa: …)» en tarjeta de ancho mínimo y normal, Then el nombre ocupa ≥ su ancho natural, la insignia termina en «…» sin desbordar y el tooltip muestra el texto completo (capturas en `docs/qa/39/`).
- Given `b.txt, A/, a.rs, B/, .git/, z/`, Then el orden es `.git, A, B, z, a.rs, b.txt`; el árbol tras N operaciones aleatorias con refresco incremental es idéntico al listado completo.
- Given el árbol WSL 21 k y el refresco incremental, Then ≈ 199 ms y ≈ 1 ms sin regresión > 10 % (antes/después).
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; `bench/noconsole.ps1`; capturas a dos anchos; benchmark del árbol antes/después. QA valida contra FR-31/32/33 y §9.4–9.6, no solo que funcione.
**Notas de arquitectura:** §9.4 (consola), §9.5 (orden), §9.6 (insignia); R16.

## 🔗 Relacionado
[[38-barra-titulo-personalizada]] · [[40-shell-por-defecto-abrir-claude]] · `docs/prd.md` FR-31…33, S61, S65–S67
