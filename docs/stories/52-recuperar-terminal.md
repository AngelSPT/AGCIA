# 52 — Recuperar terminal / entrada bloqueada
**Objetivo:** Corregir las causas reproducibles de entrada bloqueada y añadir la acción «Recuperar terminal» con indicador de modo copia.
**Cubre:** FR-37.
**Dependencias:** —.
**Paralelizable con:** 51 (tabs.rs: regiones distintas).
**Archivos a tocar:** `crates/agm-ui/src/{term_view,input_gate,tabs}.rs`, `crates/agm-ui/src/code_view/editing.rs`, `crates/agm-core/src/{sessions,pty}.rs`, `tmux/agm.conf`, `crates/agm-core/tests/wsl_hostile.rs`
**Alcance — incluye:**
- Primero reproducir y registrar en `docs/qa/52/` cada hipótesis de §10.1 (rueda→copy-mode, clic derecho→`display-menu`, diálogo del visor en pestaña oculta, `pick_folder` colgado, foco).
- `agm.conf` + encadenado por panel (`pty.rs`): `unbind -n MouseDown3Pane` (y menús de estado); `CodeView::dismiss_dialog` al ocultarse (como `TreeView::dismiss_modals`); guard de `pick_folder` en campo con tope 60 s.
- `InputGate::reset()` con `epoch` y registro de fuga (`input_gate.rs`); registro de dueños de guard para el test AC4.
- Acción «Recuperar terminal» (menú del panel, paleta y atajo `Ctrl+Shift+R` tras comprobar que está libre): paso UI (cancelar overlays, reset, limpiar estado local, reenfocar) + paso en hilo (`cancel_copy_mode` existente, `list-clients`, reenganche `new-session -A` a la MISMA sesión).
- Indicador: consulta única diferida de `#{pane_in_mode}` (150 ms) tras rueda/mouse-up/arrastre; banda «Modo copia · Esc · Ctrl+Shift+R». Sin temporizador periódico.
**No incluye:** rediseñar el scroll del terminal; atajos de maximizar (56).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Nunca `kill-session` ni teclas al panel; mismo PID tras reenganche.
2. `InputGate::reset` con diálogos vivos: cancelar por sus dueños antes.
3. tmux 3.x: comportamiento de rueda/menú según versión (R20) — validar en Windows real.

**Criterios de aceptación**
- Given selección arrastrada o rueda arriba (modo copia), Then aparece el indicador y «Recuperar»/Esc deja teclear en ≤ 1 s.
- Given un diálogo huérfano/ModalGuard colgado simulado (hook de test), Then el atajo lo libera y el teclado llega al terminal.
- Given matar el cliente tmux del panel, Then «Recuperar» reengancha a la misma sesión con el mismo PID (test WSL).
- Given el clic derecho en un shell, Then no aparece menú de tmux (test `list-keys -T root` sin `MouseDown3Pane`).
- Given el test AC4, Then falla si algún constructor de `ModalGuard` no tiene dueño registrado o recuperación.
- Given el panel en reposo, Then 0 temporizadores/wakeups nuevos (revisión de código; la medición es de la 66).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.1 (S94, S95), R20–R22.

## 🔗 Relacionado
[[19-gate-entrada-por-ventana]] · `docs/prd.md` §2c · `docs/architecture.md` §10
