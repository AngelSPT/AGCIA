# 41 — Terminales: lista y botón «+» (S59, S63)
**Objetivo:** permitir varios terminales por carpeta con botón «+», lista tipo VS Code y foco por clic, como vista sobre el `Layout` existente.
**Cubre:** FR-28 (1, 2, 4, 5), NFR-1, NFR-2, NFR-4, NFR-6; S59, S63.
**Dependencias:** 40. Paralelo con 43 (no comparten ficheros).
**Alcance — incluye:**
- `Layout::add_balanced(rects)` pura y con test: divide la hoja de mayor área (ancho→`Horizontal`, alto→`Vertical`), respeta `can_split` (32/16) y toma el foco.
- UI: con 1 panel no hay lista, solo «+» y «Claude» en la cabecera del panel; con ≥ 2, columna fija a la derecha (`widths.term_list`, token) con «+»/«Claude» y una fila por terminal en orden de `PaneId`: glifo, etiqueta `bash 1`/`claude 2` (tipo + sufijo `n` de la sesión `<slug>-<n>`), activa resaltada, clic → `focus_pane`. Código en módulo propio.
- Numeración: `pick_free_session` da el menor `n` libre; los números no son monótonos.
- Cabecera: con varios paneles, glifo agregado de la pestaña (sin casar por `pid` en reposo).
**No incluye:** botón «×» y su confirmación (story 42), reutilización de nombres tras el kill, prueba con 10 terminales (42/50), menú «Archivo».

**Riesgos técnicos que Dev y QA deben cubrir**
1. Con 10 terminales el layout no degenera bajo `MIN_PANE`; `add_balanced` falla limpio al no caber.
2. La lista refleja exactamente el `Layout` también tras dividir/mover/restaurar; sin pérdida de columnas con 1 panel (NFR-1).
3. `layout.json` pre-v1.1 se carga sin pérdida; sin campos nuevos obligatorios.
4. Sin sondeo ni temporizadores nuevos (NFR-6); el glifo no se calcula casando `pid` en reposo.

**Criterios de aceptación**
- Given «+», Then aparece un terminal con sesión tmux distinta (`<slug>-<n>` libre), cwd = carpeta, sin tocar los existentes.
- Given ≥ 2 paneles, Then la lista muestra una fila por panel en orden de creación con etiquetas `bash 1`/`claude 2` que coinciden con `tmux ls`; el clic enfoca el panel y el activo se resalta.
- Given cerrar y reabrir la ventana, Then se restauran todos los terminales (mismos PID, mismo orden).
- Given un `state.json` anterior a v1.1, Then carga sin pérdida.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; test de `add_balanced`; prueba real con 4 y 10 terminales; capturas en `docs/qa/41/`. QA valida contra FR-28 y §9.2.
**Notas de arquitectura:** §9.2; R14.

## 🔗 Relacionado
[[40-shell-por-defecto-abrir-claude]] · [[42-terminales-cierre-confirmado]] · `docs/prd.md` FR-28, S59
