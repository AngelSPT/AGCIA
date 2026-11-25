# 69 — Barra de desplazamiento: núcleo y árbol de archivos
**Objetivo:** Crear la barra vertical dinámica estilo VS Code (geometría pura + elemento GPUI propio + tokens) y adoptarla en el árbol de archivos.
**Cubre:** FR-51, FR-52.
**Referencias:** architecture §11.1, §11.2 (árbol), R35, R41; S141–S143, S148–S152.
**Dependencias:** —.
**Paralelizable con:** 71 (ola 1; no comparten archivos).
**Archivos a tocar:** `crates/agm-core/src/scrollbar.rs` (nuevo) y `lib.rs`, `crates/agm-ui/src/scrollbar.rs` (nuevo) y `lib.rs`, `crates/agm-ui/src/tree_view.rs`, `crates/agm-theme/src/*` (tokens y `PAIRS`)
**Alcance — incluye:**
- `agm-core::scrollbar`: `Metrics{content, viewport, offset}`, `thumb(m, track, min_thumb) -> Option<Thumb{start,len}>` (`None` si `content <= viewport`), `offset_for_thumb`, `page_toward`, `clamp` y política `Fade` (`Hidden | Dim | Full`) con `Instant` inyectado.
- `agm-ui::scrollbar`: `ScrollbarElement` (último hijo, absoluto sobre el borde derecho, superpuesto sin reservar ancho), parametrizado por `Axis`; `trait ScrollSource` con adaptadores para `UniformListScrollHandle` y `ScrollHandle`. Clic en pulgar = arrastre con desfase de agarre; clic en canal = paginar (Mayús salta al punto); `MouseMove`/`MouseUp` en fase Capture durante el arrastre; `stop_propagation` sobre su hitbox; nunca llama a `focus`; sin `on_drag` de GPUI.
- Fundido: `Full` por hover del contenedor, cambio de `offset` o arrastre; un solo disparo coalescido de ~1 s (`motion.fade_delay_ms`) al estilo `arm_mode_probe`; transición con `agm_core::motion::Motion` (≤ 150 ms; 0 con «reducir animaciones»); `motion::mix` entre tokens.
- Tokens: `scrollbar_hover`, `scrollbar_active` (≥ 3:1 sobre `bg.surface` y sobre el fondo de la terminal en `PAIRS`), `scrollbar_track`, `widths.scrollbar` (6 px)/`scrollbar_hover` (10 px), `heights.scrollbar_thumb_min` (24), `motion.fade_delay_ms`.
- Árbol: adaptador sobre `self.scroll` (`tree_view.rs`): `content = filas × alto de fila`, `offset = -offset.y`, `scroll_to` ⇒ `set_offset` del handle base.
**No incluye:** editor, manual, uso de IA, Panel (70); terminal (71/72); barra horizontal (S142; solo el `Axis` queda parametrizado); marcas en el canal (S143).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Orden de hitbox frente a `uniform_list` y captura fuera de la ventana (Win32 sin `SetCapture`) (R35; **Windows real**).
2. Fundido que deje temporizadores vivos (R41; **Windows real**).
3. Menú contextual y `on_drop` de `arbol-zona` con la barra visible (FR-52 AC3).

**Criterios de aceptación**
- Given `Metrics` de ejemplo, Then los tests de `thumb` cubren tamaño proporcional, posición, clamp, extremos, mínimo de pulgar, `content <= viewport => None`, `offset_for_thumb` y `page_toward` (FR-51 AC2/AC3).
- Given un árbol que cabe, Then no hay barra ni hueco reservado; al expandir carpetas hasta desbordar aparece y al colapsar desaparece, sin parpadeo ni reajuste de columnas (FR-52 AC1).
- Given desplazar con rueda, teclado o «revelar archivo», Then el pulgar refleja la posición (FR-52 AC2).
- Given arrastrar el pulgar de extremo a extremo, Then recorre todo el árbol; clic en el canal pagina; mantener pulsado y salir de la vista (y de la ventana, en Windows real) sigue arrastrando hasta soltar (FR-51 AC3/AC4).
- Given usar la barra, Then el foco y el teclado no cambian (FR-51 AC5) y la rueda funciona igual.
- Given `Fade` con reloj inyectado, Then Dim → Full al hover/desplazar/arrastrar y Full → Dim tras el retardo, con un único disparo.
- Given el árbol con barra, Then el autoscroll al arrastrar un archivo (story 61), el menú contextual y la selección siguen funcionando (FR-52 AC3).
- Given cualquier color o medida nueva, Then sale de tokens de `agm-theme` (test `no_literals` y pares de contraste en verde, sin literales de color en `agm-ui`).
- Given la barra en reposo (atenuada o oculta), Then 0 wakeups, 0 temporizadores vivos y ningún fotograma pedido (test con `motion::wakeups()`); el fundido es de disparo único (S148).
- Given la barra visible junto a un divisor (story 57), Then el divisor gana en su zona de agarre y arrastrarlo sigue funcionando (S149).
- Given arrastrar un archivo del árbol a una terminal (story 61) o seleccionar texto junto al borde derecho, Then la barra no se mueve y el arrastre/selección no cambian.
- Given Windows real (WSL y Windows), Then se verifica con ratón real: arrastre fuera de la vista, scroll con rueda, divisor del árbol y arrastre de archivos junto al borde.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.1, §11.2, R35, R41.

## 🔗 Relacionado
[[57-divisores-redimensionables]] · [[61-arrastrar-archivos-a-terminal]] · `docs/prd.md` §2d · `docs/architecture.md` §11
