# 45 — Sesiones externas operables y sin estado obsoleto (S51, S67, S77)
**Objetivo:** que las filas externas del Panel global se puedan abrir y responder en la bandeja, y que «Permiso» deje de quedarse obsoleto.
**Cubre:** FR-34, NFR-6; S51, S67, S77.
**Dependencias:** ninguna dura (después de 39 si ambas tocan `panel_view.rs`). Paralelo con 46. Cierra QA 30 D2.
**Alcance — incluye:**
- Filas externas con clic «Abrir» = `open_or_focus(to_windows(cwd))` (pestaña con shell; al existir, `project_of(cwd)` reasigna la sesión a su tarjeta); cwd inexistente ⇒ aviso.
- Bandeja reutilizada con `project=None`: allow/deny por `session_id`+`seq` (`decide_pending`).
- `SessionBook::tick`: `WaitingPermission` con `pending` caducado (55 s) o sin evento durante `PERMISSION_STALE_MS = 120 s` ⇒ `Unknown` («sin confirmar»), sin repromoción por el listado; `next_wake` con ese plazo como disparo ÚNICO.
- `dismiss(session_id)`: guarda `last_event_ms` y oculta la fila hasta un evento posterior (acción local).
**No incluye:** sondeo adicional, adjuntar un `claude` que corre en otro terminal, cambios en hooks (story 30), `pid`/«Ir al terminal» para externas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Sin sondeo extra: en reposo `wakeups` no crece (NFR-6, S51); el plazo es un único `next_wake`.
2. Reloj simulado (`clock.rs`) en los tests; una fila con «Permiso» antiguo sin hook no vuelve a «Permiso» por `Blocked`.
3. Responder un permiso de una sesión ajena solo con hook vivo y `seq` vigente (sin decidir permisos viejos).
4. Descartar no toca la sesión de `claude`; reaparece solo con un evento nuevo.

**Criterios de aceptación**
- Given una sesión externa con permiso pendiente (hook real), Then la fila ofrece Abrir y la bandeja muestra allow/deny que funciona.
- Given un permiso expirado o resuelto en el TUI, Then en ≤ 60 s la fila deja de decir «Permiso»; con «Permiso» de horas sin hook vivo se degrada a desconocido/terminado y es descartable sin reaparecer.
- Given `AGM_STATS=1` en reposo con Panel visible, Then `wakeups` no crece.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; tests con reloj simulado; prueba real con un `claude` externo (p. ej. `alicia-agent`) y el hook real; capturas en `docs/qa/45/`. QA valida contra FR-34 y §9.6.
**Notas de arquitectura:** §9.6; S51, S52.

## 🔗 Relacionado
[[39-bugs-consola-insignia-orden]] · [[46-fsops-helper-y-local]] · `docs/prd.md` FR-34, S77
