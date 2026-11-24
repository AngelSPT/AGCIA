# Dev 45b — seguimiento de la story 45 (S83, D1, D3, D4, D5)

Base: bb479cb (story 45 fusionada). Commit de código: `dcd67d8`. Copias de Windows propias (`dev45b` = nuevo, `dev45bbase` = base bb479cb, `dev45bbin`), todas BORRADAS al final con `target\`. Estado/socket aislados (`dev45bt`, helper en `/tmp/dev45b/agm-helper`, `XDG_RUNTIME_DIR` temporal): nunca se tocó `~/.claude/settings.json` ni el `hook.sock` real. QA 46 corría en paralelo (`qa46*`): no se tocó.

## Cambios
1. **D1 / S83 (`panel.rs::next_wake`)**: el plazo ÚNICO de 120 s de la sesión en «Permiso» más antigua ya no exige el Panel visible. Sigue siendo: solo mientras exista una sesión en `WaitingPermission` (no `stale`, no descartada); al vencer, el driver despierta, `tick` degrada a «Desconocido · sin confirmar», emite la instantánea y la insignia «Panel N» y «N esperando permiso» se refrescan. No hay consultas a `claude agents` (no toca `next_due`) y, sin sesiones en Permiso, `next_wake` es `None` (S51 intacto). La caducidad de 55 s de la bandeja sigue siendo solo con Panel visible.
2. **D3 (`panel_view.rs`)**: la sesión degradada en su tarjeta de proyecto muestra «· sin confirmar» y el botón «Descartar» (`dismiss_button`, compartido con la fila externa). Se pasó `dismiss` a `render_card`/`render_session`. El modelo ya conservaba `detail` al reasignar la sesión a su tarjeta.
3. **D4**: el rustdoc de `decidable` volvió a su sitio (estaba sobre `external_hint`).
4. **D5**: ver abajo.

## Tests
- Modelo (reloj simulado, `panel::tests`): `s83_panel_oculto_el_disparo_de_120_s_baja_la_cuenta_y_sin_permisos_no_hay_plazo` (dos permisos con Panel oculto: 1.er disparo a +120 s de la más antigua baja la cuenta 2→1 con instantánea, 2.º disparo 1→0, luego `next_wake None`, `reconcile_due` falso, 0 plazos sin Permiso) y `d3_al_abrir_una_fila_externa_degradada_su_tarjeta_conserva_sin_confirmar_y_se_puede_descartar` (set_projects → tarjeta con `Unknown`/«sin confirmar»; dismiss la oculta; un hook nuevo la devuelve sin «sin confirmar»). Se actualizaron los dos tests de la 45 que fijaban `next_wake None` con Panel oculto.
- Driver con helper real (`tests/panel_driver.rs`): `s83_panel_oculto_el_disparo_unico_de_120_s_degrada_el_permiso_sin_consultas` (reloj adelantado a −0,6 s; sin más mensajes el hilo despierta solo, entrega `Unknown`, 0 consultas, y luego 0 vueltas en 3 s).
- WSL: `agm-core --test panel_driver --include-ignored` **10 OK**; `agm-core --lib panel::` **64 OK** (incl. los 2 nuevos). La corrida completa `--lib --include-ignored` dio 278 OK y 3 fallos de `helper_client::tests::*_con_helper_real` (carrera de helper al correr en paralelo con otros procesos del host); esos 3 pasan solos y con `--test-threads=1` (8 OK de `helper_client`).
- Windows: `cargo.exe test -p agm-ui -p agm-theme`: `agm-ui` **44 OK**, `agm-theme` OK.

## E2E Windows (app real `--features test-hooks`, hook `agm-helper hook` REAL contra el helper aislado)
- **Panel oculto + permiso sintético** (`bench/e2e45b-s83.sh`, `qa/log-new.txt`, `hook-new.txt`): permiso a las `…772849`; `panel: rev 3 · 1 esperando permiso`. A `…892850` (**+120,001 s**) sale `rev 4 · 0 esperando permiso` sin hook ni consulta. `driver_wakeups` 6 → **7** (el único disparo) y constante en 7 durante los 50 s siguientes (con 0 sesiones en Permiso, vueltas constantes). Capturas: `new-1-permiso-panel-oculto.png` (pestaña «Panel 1», barra «1 esperando permiso») y `new-2-135s.png` (ambos desaparecen; el «1 trabajando» es la sesión real de `claude` del host).
- **D3** (`bench/e2e45b-d3.sh`, `d3-2-tarjeta-tras-abrir.png`): la fila REAL `alicia-agent` abierta con `openext` queda en su tarjeta como «? Desconocido · sin confirmar» con «Descartar».
- Contraste con la base: ya documentado en QA 45 (`docs/qa/45/qa/e1-panel-oculto-130s-insignia-obsoleta.png`: 131 s después el chip y la barra seguían contando); no se repitió.

## Puertas NFR (release SIN ganchos; base = bb479cb, new = 45b; host cargado: QA 46 midiendo en paralelo, 4–86 %)
| NFR | base | new | Δ | Límite |
|---|---|---|---|---|
| NFR-2 `--bench latency` n=200 ×5 (base primero siempre), app p50 ms | 1,263 / 1,392 / 2,123 / 1,866 / 1,220 (media 1,573, mediana 1,392) | 1,634 / 1,864 / 1,213 / 1,585 / 1,620 (media 1,583, mediana 1,620) | **+0,01** (media) | < 10 absoluto; +1 relativo: PASA |
| NFR-6 idle 5 min ×3, `--cmd bash --no-tmux`, media % de un núcleo | 0,0483 / 0,0859 / 0,0643 (0,0662) | 0,0535 / 0,0956 / 0,0429 (0,0640) | **−0,002 pt** | < 1 %; +0,1 pt: PASA |

NFR-1 no se midió (no se tocó nada del arranque).

## D5 (NFR-2 +0,5–0,7 ms atribuido a agm-core de la 45)
Buscado ~20 min y sin causa localizada. Lo que se vio:
- El diff de la 45 en `agm-core` es solo `panel.rs` (modelo de sesiones) y `panel_driver.rs` (un `Msg::Dismiss` y su método); nada de eso corre en la ruta tecla → pantalla ni en el bucle de pintado: el modelo vive en el hilo del driver, que duerme sin plazo en reposo.
- Midiendo bb479cb (con la 45) contra 45b (mismo código salvo `next_wake` y la fila de la UI) el resultado es indistinguible (+0,01 ms de media; el orden y la carga del host mueven una ronda suelta hasta ±0,9 ms: base r3 = 2,123 y new r3 = 1,213). Coherente con la lectura del QA: variación bimodal de ~0,5 ms ligada a diseño/planificación del binario, no a trabajo añadido.
- No se compiló una base pre-45 (46472dd) en esta sesión; queda como única comprobación pendiente si se quiere cerrar D5 del todo. Se deja anotado, sin cambio de código.

## Limpieza
Borrados: `C:\Users\angel\dev\dev45b`, `dev45bbase`, `dev45bbin` (con `target\`, ejecutables, `bench\results`), `%TEMP%\agm-*` propios, procesos de la app, sockets tmux `dev45b*` y `dev45t`, `/tmp/dev45b`, mis `/tmp/agm-iso-*` (creados desde el inicio de la sesión) y el `target/` del worktree. Resultados que se conservan: `docs/qa/45b/qa/` (capturas, logs, JSON de las puertas) y los scripts `bench/dev45b.ps1`, `run45b.sh`, `gate45b.ps1`, `e2e45b-s83.sh`, `e2e45b-d3.sh`. Sin Monitors ni procesos en segundo plano.
