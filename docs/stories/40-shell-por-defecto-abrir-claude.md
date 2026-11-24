# 40 — Shell por defecto y «Abrir Claude aquí» (S58, S60, S62)
**Objetivo:** que una pestaña/carpeta nueva abra un terminal de shell (no `claude`) y que `claude` solo se lance con la acción explícita «Abrir Claude aquí».
**Cubre:** FR-27, NFR-1, NFR-2, NFR-4, NFR-6; S58, S60, S62; R14, R15.
**Dependencias:** ninguna (paralelo con 39). La 41, 44 dependen de ella; cadena 40→41→42 sobre `tabs.rs`.
**Alcance — incluye:**
- Pestaña nueva ⇒ panel 0 `Bash` con `Tab.cmd = "bash"`; el comando de Claude sale siempre de `WorkspaceConfig.cmd` vía `cmd_for(kind, &cfg.cmd)` en `split_pane`, `restart_pane` y `restore`. Pestañas v1 conservan `cmd="claude"`; CLI efímeras (`--cmd`) sin cambios.
- «Abrir Claude aquí»: panel nuevo `Claude` con cwd = carpeta de la pestaña (`split_pane(kind=Claude)`), nunca escribe en un shell; accesible desde la paleta, el menú/cabecera del panel y el estado vacío.
- Recuperación: `needs_recovery` exige `is_claude_cmd(cmd)`; un shell nunca recibe `--continue` (arranca `exec bash`).
- Fixtures de compatibilidad: `state.json` v1 (con/sin `layout`, `kind` ausente) y v1.1 mixto.
**No incluye:** lista de terminales, botón «+» (story 41), cierre por terminal (42), menú «Archivo» (44), cambios de formato de `state.json` (sin campo nuevo ni cambio de versión).

**Riesgos técnicos que Dev y QA deben cubrir**
1. `Tab.cmd="bash"` mal leído lanzaría `--continue` en shells (R15): test explícito con shell muerto y con claude muerto.
2. Un layout v1 con paneles `claude` sigue siendo `claude`; lectores v1 leen un estado v1.1 sin pérdida.
3. Nada de texto enviado a un shell ocupado (S60). `tabs.rs` concentra cambios: módulos propios para lo nuevo (R14).
4. Con `bash` por defecto, NFR-1/4/7 no empeoran.

**Criterios de aceptación**
- Given una carpeta recién abierta, Then `tmux list-panes -F #{pane_current_command}` muestra el shell y ningún `claude`.
- Given «Abrir Claude aquí», Then `claude` corre en un panel/terminal nuevo con el cwd correcto.
- Given un layout guardado con un shell y un claude, When reinicio, Then cada uno se reconecta como estaba (mismos PID); un shell muerto no recibe `--continue`; un claude muerto sí (story 11).
- Given los fixtures v1 y v1.1, Then cargan sin pérdida y los tests pasan.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; tests de fixtures; comprobación real con `tmux list-panes`; capturas de paleta y estado vacío en `docs/qa/40/`. QA valida contra FR-27 y §9.1.
**Notas de arquitectura:** §9.1; R14, R15.

## 🔗 Relacionado
[[39-bugs-consola-insignia-orden]] · [[41-terminales-lista-y-mas]] · `docs/prd.md` FR-27, S58, S60
