# Story 72 — Barra en las terminales: notas de verificación del Dev

Rama `worktree-agent-ae5d88f9b0892516f` (master `2682bef` incluido). Sin mediciones NFR (story 75).

## Diseño (resumen para QA)
- `agm-core::tmuxscroll::BarCtl`: política pura de la barra de una terminal (reloj inyectado). Una orden en vuelo y la
  última gana; arrastre ⇒ `Goto{n}` (entra solo en modo copia; pulsar y soltar sin mover no envía nada); soltar en el
  fondo ⇒ `Cancel`; soltar en otro punto ⇒ queda en modo copia (como la rueda); degradado ⇒ nada durante el arrastre y UN
  `goto-line` al soltar. La posición optimista se guarda **desde el fondo** (el `N` de `goto-line`), así que con salida
  continua el fondo sigue siendo el fondo (defecto encontrado y corregido en Windows real, ver abajo). Mientras viaja un
  `Cancel` de la barra las teclas se retienen (tope 5 s / 64 KiB) y se entregan al llegar la respuesta.
- Consultas (S154): (a) por salida, armada al PINTAR el panel (los ocultos quedan `stale`), 400 ms de silencio y como
  mucho 1 cada 2 s, desactivada en degradado; (b) la diferida de la story 52 ahora pide el estado ampliado
  (`scroll(Query)`, respaldo `probe_copy`) y solo lo adopta con la barra quieta; (c) `on_hover` del panel si hay datos
  viejos. Rueda optimista ±5 líneas. Recuperar (Ctrl+Shift+R / botón de la banda) y el reenganche reinician la barra.
- `agm-ui::term_view`: adaptador `TermSource` (tmux o rejilla local con `cfg.tmux == None`); la barra es el último hijo
  del `div` del terminal; las órdenes se envían desde la vista por su canal de mensajes (`Msg::Bar`), nunca desde el
  evento. Soltar SOBRE la franja una pulsación empezada en el terminal (selección / informe de ratón a tmux) se cierra como
  un soltar normal (`release_outside(.., on_bar = true)`, sin la cancelación del core): sin esto, con la story 70 aún sin
  fusionar, el «up» se lo comía la franja y tmux quedaba en un arrastre de selección.
- `agm-ui::scrollbar`: `ScrollSource::drag_start/drag_end` (métodos por defecto vacíos; cambio mínimo, compatible con el
  `foreign_press` de la story 70).
- `agm-app`: `TmuxOps::degraded` = `ScrollRoute::degraded()`. Aviso único por app en la propia terminal: «Barra de la
  terminal en modo lento: reinstala el helper para una barra fluida».

## Tests
- `agm-core` lib: `barctl_*` (5): sin barra sin historial/alternativa; arrastre + soltar en el fondo (retención de
  teclas y tope); soltar arriba = modo copia, rueda y canal; degradado; consultas por salida ≤ 1/2 s y 0 en reposo con
  contador (`sent_ops`); historial creciendo durante el arrastre.
- `agm-core/tests/tmux72.rs` (tmux REAL + cliente real con `script`, helper real, sockets `agm-d72-*`): «sin camino de
  bloqueo» con arrastre ×5 (posición real de tmux = pulgar; soltar en el fondo y el shell recibe las teclas), soltar
  arriba + Esc, canal, pantalla alternativa; degradado (0 órdenes durante el arrastre, 1 al soltar, aviso único); arrastre
  al fondo con salida continua ×3.
- `agm-ui`: `adaptador_de_terminal_arrastre_y_soltar`. `agm-ui` 81/81.
- `scripts/check.sh` (`AGM_WIN_DST=…/agm-d72`): OK en la 5.ª ejecución. Las anteriores fallaron solo por intermitentes
  ajenos: `dead_pane` (3 veces; pasa suelto 3/3) y `agm-helper hook::un_unico_receptor_por_socket` (1 vez).

## Windows real (release `--features test-hooks`, helper propio `/tmp/agm-d72/agm-helper`, socket `agm-d72-t`)
Otra instancia de prueba (story 74) robaba el primer plano: el harness `bench/dev72-in.ps1` aborta si pierde el primer
plano justo antes de pulsar y añade entrada por mensajes a NUESTRA ventana (`pdrag`, `pclick`, `pwheel`, `ptype`,
`penter`; capturas con `PrintWindow`), que no depende del primer plano. Esc y Ctrl+Shift+R se probaron con teclado real
(SendInput) verificando el primer plano. Evidencias en `docs/qa/72/`.

| AC | Resultado |
|---|---|
| Barra tras `seq 1 5000`, pulgar al fondo; sin historial no hay | OK (01). 2–3 consultas tras la salida y luego ninguna |
| Arrastre navega (tmux `scroll_position` = pulgar) y banda de modo copia | OK (02: `pos=2752` con el pulgar a mitad) |
| Soltar en el fondo ⇒ vista viva y se teclea | OK (03). Repetido: 10/10 y 10/10 (dos tandas, gesto fondo→arriba→medio→más allá del fondo) |
| Con salida continua (bucle `date` 25 s) soltar al fondo | **Defecto encontrado** (quedaba en modo copia en la última línea) **y corregido** (2.º commit): 6/6 vista viva, 9 consultas en 26 s |
| Esc / Ctrl+Shift+R / botón «Recuperar» | OK: salen del modo copia y el pulgar vuelve al fondo (04); se teclea después |
| Rueda | OK: pulgar en 675–698 px = posición de tmux (`pos=595`) (05) |
| less / vim (pantalla alternativa) | Sin barra (06, 07); al salir vuelve |
| 3 paneles divididos y maximizado | Barras independientes (08: uno en modo copia arriba, otro de vuelta al fondo, otro intacto); maximizar/restaurar recalcula (09) y soltar al fondo en el maximizado deja teclear |
| Degradado (helper compilado de `b91e99c^1`, sin `tmux`) | Aviso único; sin consultas por salida; soltar arriba aplica UN `goto-line` (pulgar = tmux); soltar al fondo ⇒ `cancel` (~250–400 ms por `wsl.exe`) y lo tecleado justo después llega: 6/6 |
| Soltar un archivo del árbol sobre la franja (61) | Inserta `'a72.txt'`, la barra no se mueve (10) |
| Selección desde el terminal soltada sobre la franja | tmux sale del modo copia y se teclea; la barra no se mueve (11) |
| Divisor junto a la barra (57) | El divisor gana: arrastrarlo cambia los anchos (33/63 columnas) |
| Reposo | 40 s sin consultas ni cambios en `renders`/`wakeups` (3 paneles con barra) |

## No verificado / riesgos para QA
- **`claude` real no probado** (escribiría en `~/.claude`, que es solo lectura en esta sesión): sustituido por salida
  continua sintética. Pendiente: arrastrar durante la salida de Claude y teclear después.
- Ctrl+V (story 60) no repetido en e2e (código no tocado salvo la retención durante un `cancel`).
- La barra se enciende (`Full`) cuando crece el historial con salida (el desplazamiento cambia): fundido de un disparo,
  solo con salida; R41 con 6 terminales lo mide la 75.
- Con la story 70 sin fusionar, moverse con el botón pulsado SOBRE la franja no se informa a tmux (la selección se detiene
  en la franja); el soltar sí se cierra. Al fusionar la 70 (`foreign_press`) pasa a funcionar también el movimiento.
- Preexistente (no de la barra): rueda en `less` mete a tmux en modo copia de la pantalla alternativa (binding por
  defecto de tmux 3.4); teclear en modo copia con dígitos puede abrir el prompt de repetición de tmux.
- Un soltar perdido por foco robado (otra ventana capturando el ratón) deja el modo copia con su banda: recuperable con
  Esc/Ctrl+Shift+R (visto solo con la otra instancia de prueba moviendo el ratón real).

## Limpieza
Borrados `C:\Users\angel\dev\agm-d72` (con `target\`), `C:\Users\angel\dev\agm-d72run`, `/tmp/agm-d72` (helpers propios),
servidores y sockets tmux `agm-d72-*`; sin `%TEMP%\agm-*` propios. El `target/` del worktree se borra al terminar.
