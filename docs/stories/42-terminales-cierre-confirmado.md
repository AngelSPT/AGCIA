# 42 — Terminales: cierre por terminal con confirmación (S42, S63)
**Objetivo:** cerrar un terminal concreto con «×», pidiendo confirmación solo si hay un proceso distinto del shell, y validar 10 terminales.
**Cubre:** FR-28 (3, 4, 6), NFR-4, NFR-7, NFR-6; S42, S63.
**Dependencias:** 41. Paralelo con 44.
**Alcance — incluye:**
- «×» por fila → `request_close_pane(id)`: `fg(&[sesión])` en segundo plano; proceso distinto del shell ⇒ diálogo S42 (variante «terminal», «No volver a preguntar» compartido); si no, cierra directo; mata SOLO esa sesión tmux.
- «×» del último terminal ⇒ `request_close` de pestaña. Panel muerto se cierra sin confirmar.
- Reutilización de nombres: `KillTracker` reserva el nombre hasta confirmar el `kill-session`; el `n` se reutiliza solo tras el kill.
- Re-medir NFR-4 y NFR-7 con 10 terminales.
**No incluye:** cerrar pestaña/ventana (no cambia: la ventana nunca mata, Ctrl+Shift+K desacopla), atajo de cierre por teclado nuevo.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Carrera entre `kill-session` y reutilizar el nombre (09 #3): nunca una sesión viva ni de otra carpeta.
2. `fg` con tmux lento: el diálogo no bloquea el hilo de UI; cerrar un panel muerto no pregunta.
3. Cerrar uno no altera foco/orden de los demás; `Layout::close` reasigna el espacio.
4. NFR-4 con 10 terminales: ~9,8 MB/panel (referencia Private WS); informar la cifra y comparar con el límite de 150 MB (Pasa) / 250 MB (Marginal).

**Criterios de aceptación**
- Given un terminal con `claude` en primer plano, When pulso «×», Then aparece el diálogo S42; con un shell ocioso cierra sin preguntar; solo termina su sesión y los demás siguen.
- Given el último terminal, When pulso «×», Then se comporta como cerrar la pestaña.
- Given cerrar y crear un terminal enseguida, Then nunca reutiliza el nombre de una sesión viva.
- Given 10 terminales, Then NFR-4 (Private WS) y NFR-7 (< 2 s) siguen en «Pasa» o se documenta la cifra con su límite; cerrar y reabrir la ventana restaura los 10 (mismos PID).
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; `bench/ram.ps1` y restauración con 10 terminales antes/después; capturas del diálogo en `docs/qa/42/`. QA valida contra FR-28 y §9.2.
**Notas de arquitectura:** §9.2; S42.

## 🔗 Relacionado
[[41-terminales-lista-y-mas]] · [[44-menu-archivo-favoritos]] · `docs/prd.md` FR-28
