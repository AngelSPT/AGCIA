# Story 52 — evidencia del Dev (FR-37, §10.1)

Todo con tmux real y sockets propios `agmdev52-*` / `dev52-*` (matados al terminar). Sin mediciones NFR (S84).

| # | Hipótesis (§10.1) | Reproducida | Evidencia | Corrección |
|---|---|---|---|---|
| 1 | Rueda → modo copia | Sí | `repro-tmux-pty.py <agm.conf> wheel` (cliente tmux real en un pty, rueda SGR `ESC[<64;5;5M` ×2): `pane_in_mode=1` y la orden tecleada NO llega al shell. Test `recover52::rueda_en_modo_copia_*` | Por diseño la rueda sigue siendo de tmux (scroll del historial). Indicador (consulta única diferida a 150 ms tras rueda/soltar/arrastre/tecla con la banda visible), banda «Modo copia · Esc para salir · Ctrl+Shift+R» + «Recuperar»; `Esc` sale también con `mode-keys vi` (`agm.conf`: `copy-mode-vi Escape = cancel`) |
| 2 | Menú de tmux por clic derecho | Sí | `repro-tmux-pty.py <conf antigua> right`: el menú aparece en la salida del cliente («Horizontal Split», «Swap Up») y la tecla `v` siguiente parte el panel (2 paneles); con la conf nueva no hay menú y queda 1. Test `recover52::el_clic_derecho_*` (servidor antiguo + argv de la app) | `agm.conf` desvincula `MouseDown3Pane/Status/StatusLeft/StatusRight` y las `M-` ; el argv de la app lo encadena por panel (`MOUSE_MENU_KEYS`, `unbind-key -q -n`) para servidores ya iniciados; la app envía además el «up» del botón derecho |
| 3a | Diálogo del visor en pestaña oculta | Por código (no hay UI sintética del visor en otra pestaña) | `editing.rs` cierra el gate de la ventana; su diálogo solo se pinta/atiende en la pestaña activa | `CodeView::dismiss_dialog` (≡ «Cancelar», conserva el texto); `render` cancela los de pestañas no activas (como `stale_modal_sessions` del árbol) |
| 3b | `pick_folder` colgado | Por código | El guard vivía solo dentro del futuro del selector | Guard en campo `pick_guard` con tope de 60 s (una espera, solo con el selector abierto) y liberado por «Recuperar» |
| 4 | Foco perdido | No reproducible aislado | — | «Recuperar» hace `focus.focus` + `set_focused(true)` en el panel |
| 5 | `ConPty::write` bloqueante | No reproducible (exige pipe lleno) | — | Sin cambio (fuera del alcance de la story; la recuperación reengancha un cliente muerto). Riesgo residual para QA |
| 6 | Estado local residual | Por código | `swallow_space`, `preedit`, `selecting`, `down_here` | «Recuperar» los limpia |

## Gate de entrada (AC2, AC4)
- `InputGate::reset()` + `epoch`; `ModalGuard::drop` no resta si la epoch cambió (test `reset_abre_el_gate_*`).
- AC4: `input_gate::RESET_OWNERS` + test `todo_constructor_de_guard_tiene_dueno_de_recuperacion` (falla si aparece un `.block()`/`.block_with(` sin registrar).
- App real (build `test-hooks`, `AGM_TEST_SCRIPT=gate52,orphan,gate52,recover,gate52`): `guards=1 bloqueado=true` tras filtrar un guard huérfano; `recover` → «FUGA de gate: 1 guard(s)» y `guards=0 bloqueado=false epoch=1`.

## Modo copia en la app real (AC1)
`AGM_TEST_SCRIPT=gate52,armprobe,recover,armprobe,gate52` con `tmux copy-mode` externo: `modo copia de tmux: true` a ~370 ms del evento; `recover` → `modo copia libre=true` a 235 ms y `in_mode=0` (mismo PID).

## Cliente muerto (AC3)
- Linux: `recover52::matar_el_cliente_*` (kill -9 del cliente → `Detached`; mismo argv con `new -A` → mismo `pane_pid`, 1 sesión; sesión borrada → `SessionGone`, no se crea otra).
- Windows ConPTY: `wsl_hostile::recuperar_reengancha_el_cliente_muerto_a_la_misma_sesion_con_el_mismo_pid` ok.
- App real: kill -9 del cliente del panel → `clientes=[]`; «Recuperar» (`cliente=Detached` → «se reengancha») → un cliente nuevo, `pane_pid` idéntico (2588239), una sola sesión.
