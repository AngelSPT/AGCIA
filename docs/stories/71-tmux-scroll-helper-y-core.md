# 71 — Scrollback de tmux: núcleo y canal del helper
**Objetivo:** Dar a la UI una vía rápida y sin sondeo para consultar y mover el scrollback de tmux (formato ampliado, tipos del núcleo y feature `tmux` del helper con fallback a `wsl.exe`).
**Cubre:** FR-54 (base, sin UI).
**Referencias:** architecture §11.3 (estado, canal del helper), R36, R37; S154–S157.
**Dependencias:** —.
**Paralelizable con:** 69 (ola 1; no toca `agm-ui` salvo `main.rs` en la 72).
**Archivos a tocar:** `crates/agm-core/src/sessions.rs`, `crates/agm-core/src/tmuxscroll.rs` (nuevo) y `lib.rs`, `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/*`, `crates/agm-core/src/helperpool.rs` (o equivalente), tests de integración WSL
**Alcance — incluye:**
- Ampliar `probe_mode_argv` (`sessions.rs`) de forma aditiva con `#{pane_in_mode} #{pane_id} #{history_size} #{scroll_position} #{alternate_on} #{pane_height}`; `parse_probe` admite los campos extra y trata los faltantes (formato viejo) como «desconocido».
- `TmuxScroll{in_mode, pane_id, history, pos, alt, height}`, `TmuxOp{Query, Enter, Goto{n}, Cancel}` y funciones puras: `Metrics` en líneas (`content = history + height`, `viewport = height`, `offset = history − pos` contado desde arriba, `pos` vacío ⇒ 0), `has_bar(alt, history)`, `goto_line_for(offset)`.
- `agm-proto`/helper: feature `tmux` en `HelloOk` con tramas `0x12 TMUX_REQ{socket, session, op}` → `0x92 TMUX_STATE` (o `ERROR`), sin subir `PROTO_VERSION`; el helper ejecuta `tmux -L <socket>` en local con argv separados, socket y sesión validados con `valid_session` y tope de 2 s, y devuelve el estado tras cada orden.
- `TmuxOps`: nueva `scroll: Arc<dyn Fn(TmuxOp) -> Option<TmuxScroll>>` que usa el `HelperPool` de la distro si hay feature y, si no, `wsl.exe` en modo degradado (consultas puntuales; el arrastre aplicará `goto-line` una vez al soltar, con aviso único «reinstala el helper para una barra fluida»).
**No incluye:** integración en `TermView`, política de consultas y arrastre (72); cambios de UI; fuente local sin tmux (72).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Compatibilidad con helper viejo y con cliente viejo (tramas aditivas, `serde(default)`); degradado a `wsl.exe` verificado.
2. Inyección: socket/sesión siempre validados, nunca por shell (R36).
3. Coste: cada `wsl.exe` cuesta 0,1–0,5 s; el camino rápido por helper debe responder en ≪ 100 ms (R36/R37).

**Criterios de aceptación**
- Given salidas de `display-message` con y sin los campos nuevos, Then `parse_probe` produce `TmuxScroll` o «desconocido» sin pánico; las pruebas de la story 52 (modo copia/recuperar) siguen en verde.
- Given `history`, `pos`, `height`, `alt`, Then las métricas (`content`, `viewport`, `offset`) y `has_bar` cumplen los casos: sin historial ⇒ sin barra; `alt = 1` ⇒ sin barra; `offset = history − pos` contado desde arriba (como cualquier barra): extremo superior ⇒ offset 0; fondo (vista viva) ⇒ offset máximo (`content − viewport`).
- Given tmux real en WSL, Then un test de integración comprueba `Enter`, `Goto{n}` (`scroll_position` = n), `Cancel` (sale del modo copia) y `alternate_on` con una app en pantalla alternativa.
- Given el helper, Then las tramas 0x12/0x92 hacen ida y vuelta (test de proto), con socket/sesión inválidos rechazados y tope de 2 s; `PROTO_VERSION` no cambia y un cliente sin la feature usa el degradado.
- Given el modo degradado, Then las consultas funcionan por `wsl.exe` y se emite el aviso una sola vez.
- Given Windows real con el helper instalado, Then una consulta `Query` y un `Goto` por el pool de la distro responden de forma fluida (medir latencia y anotarla en `docs/qa/71.md`).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.3, R36, R37, S154–S157.

## 🔗 Relacionado
[[52-recuperar-terminal]] · [[63-uso-ia-helper-y-cache]] · `docs/prd.md` §2d · `docs/architecture.md` §11
