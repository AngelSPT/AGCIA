# Dev 49 — Spike: arrastrar del árbol hacia el Explorador (FR-35, S79, R18)

**Veredicto: VIABLE e integrado** (cambio acotado, sin parchear GPUI core).

## Hallazgo clave
`gpui-pre` 0.3.12 ya define el protocolo de arrastre saliente, que la nota S69 daba por inexistente:
`Interactivity::external_drag_payload::<T>` (tras `on_drag`), `PlatformWindow::can_start_external_drag/start_external_drag`
(solo `false` por defecto) y los `FileDropEvent::{Entered,Pending,Submit,Exited,Ended}` con los que el core suspende el
arrastre interno, lo restaura si el puntero vuelve a la ventana y lo libera con `Ended`. Faltaba el backend de Windows.

## Qué se hizo
- **Vendor (`AGM PATCH (story 49)`)**: `external_drag.rs` (nuevo: `IDataObject` con `CF_HDROP`, `IDropSource`, cola del hilo, `DoDragDrop` con
  efecto COPIAR), `window.rs` (`can_start_external_drag` = true; `start_external_drag` encola y hace `PostMessageW`), `events.rs`
  (`WM_GPUI_START_EXTERNAL_DRAG`: ejecuta `DoDragDrop` y emite `FileDropEvent::Ended`), `gpui_windows.rs`. Parche regenerado
  (`vendor/gpui-pre-windows-agm.patch`) y `vendor/README.md` actualizado.
- **Reentrada (R18)**: `DoDragDrop` es modal, pero NO se llama desde el manejador del evento (donde el callback `input` está
  tomado): se despacha desde el bucle de mensajes al llegar el mensaje en cola. Durante el bucle OLE el resto de mensajes (pintado,
  tareas) se despachan con normalidad por la misma ventana; no hay `RefCell` prestado.
- **App** (`tree_view.rs`): `.external_drag_payload::<DragRow>` ofrece la ruta (`\\wsl.localhost\<distro>\…` para WSL, `C:\…` para Windows).
  Solo se activa al salir el puntero de la ventana con el botón izquierdo pulsado; el DnD interno de la 47 no cambia.
- Efecto fijo COPIAR: el origen nunca se mueve ni se borra (Mayús/Ctrl en el destino no cambian nada).

## Verificación
| Comprobación | Resultado |
|---|---|
| Windows `cargo.exe` (copia `dev49`): `agm-ui --lib` 52 | OK |
| WSL: `cargo clippy -p agm-ui --all-targets` (sin avisos nuevos en lo tocado) | OK |
| e2e REAL (`bench/e2e49.ps1`, build `--features test-hooks`, helper del worktree aislado, estado/socket aislados, ratón y teclado reales, ventana REAL del Explorador como destino), contextos W (proyecto Windows) y L (WSL): | **23/23 OK** |
| 1 arrastrar un archivo y soltarlo en la carpeta abierta del Explorador | copia con hash SHA-256 igual, origen intacto (W y L) |
| 1b ídem con una carpeta (con subcarpeta) | copia entera, origen intacto (W y L) |
| 2 Esc durante el arrastre | no se copia nada, origen intacto |
| 3 salir de la ventana y volver a soltar sobre `dir1` | el arrastre interno de la 47 mueve el archivo (hash igual), nada llega al Explorador |
| 4 arrastre interno sin salir (47) | sigue moviendo igual |
| tras cada paso | proceso vivo, `Responding`, sin ventana colgada; sin `panic` en el log |

Capturas en `docs/qa/49/` (`W-arrastrando-a.txt-drop`, `W-soltado-a.txt`, `L-arrastrando-carp-drop`, `W-arrastrando-b.md-esc`).
Primera ejecución: W4/L3/L4 fallaron por el arnés (carpeta expandida desplaza las filas; el helper requería `--features test-hooks` para
`AGM_HELPER_BIN`); corregido el arnés y repetido completo: 23/23.

## Limitaciones / honestidad
- Un solo elemento por arrastre (el árbol arrastra la fila bajo el cursor; no hay multiselección arrastrable).
- Soltar de vuelta en la propia ventana tras salir: GPUI restaura el arrastre interno (probado: mueve, no copia dos veces).
- Probado con el Explorador de Windows; no con VS Code ni otras apps. Sin mediciones de rendimiento (regla S84 del usuario); el
  arrastre interno no añade trabajo y el externo solo corre durante el arrastre (sin temporizadores, NFR-6).
- No ejercité cancelar soltando en un destino no válido (p. ej. escritorio de otra sesión); Esc sí.

## Limpieza
Borrados: `C:\Users\angel\dev\dev49` (con `target\`), `dev49-run`, `dev49-shots`, mis `%TEMP%\agm-*`, socket tmux `dev49e`, `/tmp/dev49*`,
`/tmp/agm-iso-*` míos y `target/` del worktree. La ventana del Explorador de prueba se cerró. Sin procesos en segundo plano.
