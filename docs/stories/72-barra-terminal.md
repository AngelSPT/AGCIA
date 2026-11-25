# 72 — Barra de desplazamiento en las terminales
**Objetivo:** Mostrar y operar la barra en cada `TermView` según el scrollback de tmux (o la rejilla local sin tmux), sin sondeo y sin dejar nunca la entrada bloqueada.
**Cubre:** FR-54.
**Referencias:** architecture §11.3 (cuándo se consulta, arrastre/canal ⇒ tmux, maximizado/divididos), R36, R37, R41; S144, S154–S157.
**Dependencias:** 69, 71.
**Paralelizable con:** 74 (ola 3; `term_view.rs`/`main.rs` frente a `code_view/`, sin solape).
**Archivos a tocar:** `crates/agm-ui/src/term_view.rs`, `crates/agm-ui/src/main.rs`, `crates/agm-ui/src/scrollbar.rs` (adaptador de terminal), tests de `agm-ui`/`agm-core`
**Alcance — incluye:**
- Adaptador `ScrollSource` de terminal: fuente tmux (`TmuxScroll` de la 71) o, con `cfg.tmux == None`, rejilla local (`history_size`, `display_offset`, `scroll_display`) sin consultas.
- Política de consultas: (a) tras salida del PTY, con espera de 400 ms de silencio y como máximo cada 2 s, solo en paneles pintados (el resto queda `stale`); (b) la consulta diferida de la story 52 (`arm_mode_probe`) tras rueda/arrastre/clic/tecla en modo copia; (c) al entrar el ratón en un panel `stale`. En reposo 0 consultas; nunca una por fotograma. La rueda mueve el pulgar de forma optimista (±5 líneas) y la consulta corrige.
- Arrastre/canal: pulsar sin modo copia ⇒ `copy-mode -e -t <pane>` y `copy_mode = true` optimista (aparece la banda de la 52); cada movimiento calcula `N = history − offset` ⇒ `goto-line N`, con una orden en vuelo y la última posición gana; soltar en el fondo ⇒ `cancel`; soltar en otro punto deja el modo copia como con la rueda. Nunca se envían teclas al programa del panel.
- Pantalla alternativa (`alt`) o sin historial: sin barra. Maximizado (FR-36) y divididos: estado y barra independientes por `TermView`; consulta (a) al cambiar de tamaño.
- Test «sin camino de bloqueo» ampliado con el arrastre.
**No incluye:** protocolo del helper (71); barra horizontal; marcas en el canal; scrollback propio fuera de tmux.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Desajuste pulgar↔tmux y entrada bloqueada tras arrastrar (R36; **Windows real**).
2. Consultas por salida continua de Claude (R37): ≤ 1 cada 2 s y solo paneles visibles.
3. La franja sobre el `pad()` derecho y informe de ratón al PTY (`mouse_report`): la barra no debe producir clics hacia el programa (FR-51 AC6).
4. Wakeups del fundido con 6 terminales (R41; **Windows real**).

**Criterios de aceptación**
- Given generar > 1 pantalla de salida, Then aparece la barra con el pulgar al fondo; sin historial no aparece (FR-54 AC1).
- Given arrastrar el pulgar, Then navega el historial de tmux y la posición coincide con la de la rueda; soltarlo en el fondo vuelve a la vista viva y se puede teclear al instante (FR-54 AC2).
- Given Esc/`q`/«Recuperar terminal» (`Ctrl+Shift+R`, story 52), Then salen del modo copia y el pulgar vuelve al fondo; el indicador de modo copia sigue visible y la barra nunca deja la entrada bloqueada (test de no bloqueo con arrastre).
- Given maximizado (story 56) y 3 paneles divididos, Then cada barra es independiente y recalcula tras maximizar/restaurar (FR-54 AC4).
- Given vim/`claude` en pantalla alternativa, Then no hay barra.
- Given salida masiva (NFR-5), Then el p99 de latencia no baja del objetivo con la barra activa y no hay consultas a tmux por fotograma ni en reposo (contador de consultas en test) (FR-54 AC5).
- Given sin tmux (`cfg.tmux == None`), Then la barra usa la rejilla local sin consultas.
- Given helper sin la feature `tmux`, Then modo degradado: el arrastre aplica `goto-line` una vez al soltar y aparece el aviso único.
- Given arrastrar un archivo desde el árbol a la terminal (story 61), pegar con Ctrl+V (story 60) y seleccionar texto cerca del borde derecho, Then siguen igual y no mueven la barra.
- Given cualquier color o medida nueva, Then sale de tokens de `agm-theme` (test `no_literals` y pares de contraste en verde, sin literales de color en `agm-ui`).
- Given la barra en reposo (atenuada o oculta), Then 0 wakeups, 0 temporizadores vivos y ningún fotograma pedido (test con `motion::wakeups()`); el fundido es de disparo único (S148).
- Given la barra visible junto a un divisor (story 57), Then el divisor gana en su zona de agarre y arrastrarlo sigue funcionando (S149).
- Given arrastrar un archivo del árbol a una terminal (story 61) o seleccionar texto junto al borde derecho, Then la barra no se mueve y el arrastre/selección no cambian.
- Given Windows real con `claude` real, Then arrastrar el pulgar durante salida activa, entrar/salir de modo copia y teclear después funciona; anotar resultados en `docs/qa/72.md`.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.3, R36, R37, R41.

## 🔗 Relacionado
[[52-recuperar-terminal]] · [[56-maximizar-y-navegar-terminales]] · [[69-barra-nucleo-y-arbol]] · [[71-tmux-scroll-helper-y-core]] · `docs/prd.md` §2d · `docs/architecture.md` §11
