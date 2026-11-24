# Informe del Dev — story 46 (operaciones de archivo: helper y Windows local, núcleo sin UI)

Rama `worktree-agent-a773562c96268af6f` (base `5e3426f`, stories 39–44 fusionadas). FR-35 (núcleo), NFR-6; S68, S72, S73, S80; R17.

## Qué se hizo
- **Protocolo (`agm-proto`)**: `PROTO_VERSION` sigue en 1. Tramas `FS_OP 0x0E` (petición), `FS_CANCEL 0x0F` (`{id}`) y `FS_RESULT 0x8E` (progreso con `done=false` y final con `done=true`); `FEATURE_FSOPS = "fsops"`; `Msg::FsResult`. Tipos: `FsOpReq{op: copy|move|delete|mkdir|touch|rename, src[], dst, conflict: fail|copy|replace, root, allow_src[]}`, `FsProgress{n,total,bytes}`, `FsItem{src,dst}`, `FsError{code,message,conflicts[]}`; códigos estables `conflict|outside|invalid|same|inside|noent|perm|io|cancelled|badname|unsupported`. Todo con `default`: campos futuros se toleran.
  - Semántica de `dst`: copy/move = carpeta destino existente; mkdir/touch = ruta completa a crear (padre existente); rename = NOMBRE nuevo (un componente) en la misma carpeta; delete = vacío. `conflict`: `fail` (por defecto) = no toca nada y responde `conflict` con la lista de nombres (la UI pregunta, S72); `copy` = «nombre copia», «nombre copia 2»… (pegar); `replace` = sustituye (mover tras confirmar).
- **Motor compartido `crates/agm-fsops`** (nuevo, solo `std::fs` + `sha2`; en Windows `windows` con `Win32_UI_Shell`): lo usan el helper (`agm-helper/src/fsops.rs`, adaptador del protocolo) y Windows local (`agm-core::fsops`), por lo que ambos lados cumplen el MISMO contrato y los MISMOS tests. Incluye `Queue` (cola FIFO con un único hilo trabajador, `submit`/`cancel`/`shutdown`, sin coste en reposo).
- **Confinamiento (R17)**: rutas absolutas sin `..` ni NUL; padre canonicalizado y exigido bajo `canonicalize(root)`; último componente por `symlink_metadata` (un enlace es un enlace, nunca se sigue); destino de copiar/mover canonicalizado bajo la raíz; la raíz no se puede mover/borrar/renombrar; origen == destino (`same`), carpeta dentro de sí misma o descendiente (`inside`), `replace` que destruiría el origen (`inside`); orígenes fuera de `root` solo para COPIAR y solo bajo `/mnt/<unidad>/` (letra única) o `allow_src` (comparando canónicos); Windows local acepta cualquier origen absoluto para copiar (portapapeles/Explorador). Tipos especiales (FIFO, socket, dispositivo) se rechazan en una fase de validación previa, sin tocar nada.
- **Escrituras seguras**: la copia va a un temporal `.agm-tmp-<pid>-<n>` del mismo directorio y se publica sin pisar (`hard_link`, con caída a `rename` tras comprobar en FS sin enlaces duros); un error o cancelación borra el temporal (nada truncado); se copian permisos sin setuid/setgid; enlaces copiados como enlaces (los circulares no hacen bucle); `Replace` aparta el destino y solo lo borra si todo salió bien (si no, lo restaura); un fallo (no una cancelación) deshace la copia a medias del elemento; al cancelar queda lo ya copiado y se informa en `items`.
- **Mover (S80)**: `rename`; si EXDEV (Linux 18 / Windows 17) = copiar + verificar (SHA-256 del destino y origen sin cambios: longitud y mtime) + borrar SOLO lo copiado (archivos primero, carpetas en orden inverso; lo nuevo que aparezca en el origen se respeta). Si la verificación falla se deshace el destino y el origen queda intacto.
- **Windows**: nombres validados (`<>:"/\|?*`, controles, `CON/PRN/AUX/NUL/COM1-9/LPT1-9` con o sin extensión, punto/espacio final, ≤ 255 UTF-16); renombrar solo mayúsculas permitido; borrar = papelera con `SHFileOperationW(FO_DELETE, FOF_ALLOWUNDO|NOCONFIRMATION|NOERRORUI|SILENT)` (sin `\\?\`); borrado no-papelera limpia el atributo de solo lectura. WSL: borrado definitivo (S73).
- **Progreso y cancelación**: eventos ≤ 5/s (200 ms mínimo entre eventos, verificado por test); cancelación atendida cada 256 KiB (medida < 1 s); `Queue::shutdown` y cierre del helper (stdin cerrado) cancelan y esperan ≤ 1 s para no dejar temporales.
- **Helper**: `FEATURE_FSOPS` en `HelloOk`; `FS_OP` encola (JSON inválido ⇒ `Error{code:"io"}`, sin tumbar al helper), `FS_CANCEL` desconocido se ignora; el hilo lector de stdin nunca ejecuta la operación (el `Hello` se responde con una copia en curso).
- **Cliente (`agm-core`)**: `HelperClient::fs_op/fs_cancel/has_fsops` (sin la feature NO emite ninguna trama: `Unsupported` con «reinstálalo con scripts/install-helper.sh»); `HelperPool::fs_op(distro, req, cancel, on_progress)` bloqueante, con cancelación vigilada cada 100 ms, detección de helper muerto y enrutado de `FsResult` por id (bug hallado al probar: sin añadirlo al reparto de `tree.rs` la petición esperaba para siempre); `agm-core::fsops`: `LocalFs` (cola FIFO local, `submit/cancel/shutdown`), `run_local`, `describe(&FsError)`, reexportes de tipos. Nada por `wsl.exe` con argumentos interpolados ni shell; el motor no lanza procesos (test `no_console_window` OK).
- **Para 47–49** el núcleo ya admite: origen externo, Windows→WSL y WSL→Windows por rutas `/mnt/<unidad>/…` (el helper copia desde ellas) o `\\wsl.localhost\…` leídas por el motor local, y WSL↔WSL con `allow_src`. La UI debe: encolar siempre con `conflict=copy` al pegar y `fail` al mover (reenviar con `replace` tras confirmar), mostrar `describe(error)` y pasar `allow_src` con las raíces de proyectos abiertos.

## Verificaciones
| Comprobación | Resultado |
|---|---|
| WSL `agm-fsops` (motor, 30 tests: copia/hash, nombres hostiles, copia/copia 2, conflicto, replace, mover, mover entre volúmenes con verificación y origen modificado, `..`/NUL/relativas, destino fuera, raíz, enlaces hacia fuera, circulares, colgantes, origen externo, tipos especiales, permisos/setuid, cancelación, progreso ≤ 5/s, cola FIFO) | 30 OK |
| WSL `agm-helper` `tests/fsops.rs` (por stdio, helper real; 8 tests: Hello declara `fsops` y `proto 1`, las 6 operaciones, tramas mal formadas, nombres hostiles literales sin centinelas, árbol de ataque, progreso ≤ 5/s y cancelación < 1 s, FIFO y lector no bloqueado, cierre a mitad de copia sin temporales, vigilante sin tormenta de eventos) | 8 OK |
| WSL `agm-proto` (+3 de fsops, tipos de trama sin duplicados), `agm-tree`, resto del helper | OK |
| WSL `agm-core --lib -- --include-ignored` (incluye `wsl_fs_op_por_el_pool…` con helper real, `fs_op_sin_la_feature_no_envia_nada…`, `fs_op_con_la_feature_envia_las_tramas_0e_y_0f`) | 276 OK |
| WSL `no_console_window`, `dead_pane`, `qa24_respawn` | OK |
| `cargo clippy -p agm-fsops -p agm-proto -p agm-helper -p agm-core --all-targets` | 0 avisos en lo nuevo (los 2 de `term.rs`/`tree.rs` cabecera son previos) |
| `cargo deny check` | advisories/bans/licenses/sources OK |
| Windows `cargo.exe`: `agm-fsops` (20 OK; los de enlaces son `cfg(unix)`), `agm-proto` 16, `agm-core --lib` 259 OK + 15 ignorados, `no_console_window`, build del workspace sin `agm-helper` | OK |
| Windows `fsops::papelera_de_windows_mueve_a_la_papelera` (SHFileOperationW real) | OK |
| Windows `wsl_hostile::fs_op_con_rutas_hostiles_no_ejecuta_nada` (`HelperPool::fs_op` por `wsl.exe --exec`, helper de la rama, `AGM_HELPER_TEST_BIN`): 20 nombres hostiles (`$()`, backticks, comillas, `-n`, `glob*`, saltos de línea, ñ/日本) copiar/renombrar/mover/borrar sin centinelas; `..` ⇒ `invalid`, enlace hacia fuera ⇒ `outside` sin modificar | OK |
| `scripts/check.sh` | No ejecutado entero (su sync usa la copia `agm` por defecto); se ejecutaron sus pasos por separado (arriba). `agm-theme` no se tocó (sin tokens nuevos) |

## Cifras NFR (base = `5e3426f`, new = esta rama; release `--features test-hooks`, copias de Windows SEPARADAS `dev46base`/`dev46`, binarios alternados con `bench/gate46.ps1`/`idle46.ps1`; otra ventana delante; host con carga 4–12 %)
| Puerta | Base | Nuevo | Δ | Umbral |
|---|---|---|---|---|
| NFR-2 `--bench latency` n=200 × 5, app p50 (ms) | 1,175 1,485 1,144 1,314 1,199 (mediana 1,199) | 1,253 1,137 1,110 1,039 1,375 (mediana 1,137) | −0,06 | < 10 ms, ≤ +1 ms: cumple |
| NFR-1 `startup` templado, p50 por ronda de 10 (ms), 5 rondas | 314,4 314,5 305,7 307,0 314,6 (mediana 314,4) | 309,8 309,1 306,6 298,6 296,5 (mediana 306,6) | −7,8 | Δ ≤ 5 ms: cumple |
| NFR-6 idle 6 `claude`, 5 min, n=3, media % de núcleo | 0,068 0,047 0,037 % de núcleo (media 0,050) | 0,094 0,016 0,068 (media 0,059) | +0,009 pt | < 1 %, Δ ≤ 0,1 pt: cumple |

Nota NFR-1: el valor ABSOLUTO (~306–314 ms de ventana, con picos aislados de ~700 ms por ronda en ambos binarios) sigue por encima de 300 ms en los dos binarios con esta carga de host (igual que en las stories 43/44); no es atribuible al cambio (el núcleo no se ejecuta en el arranque de la app). Repetir con el host quieto y la ventana en primer plano queda pendiente del usuario.

## Decisiones / observaciones
- Se creó un crate nuevo `agm-fsops` en lugar de duplicar el motor en el helper y en `agm-core` (la story nombra `agm-helper/src/fsops.rs` y `agm-core::fsops`: ambos existen como adaptadores finos).
- `fail` es el `conflict` por defecto: una petición sin él nunca pisa ni renombra nada.
- Residuos conocidos: (1) TOCTOU entre canonicalizar el padre y operar si alguien con acceso local cambia un directorio intermedio por un enlace en esa ventana (mismo nivel de protección que `write.rs`; el último componente nunca se sigue y los archivos se crean con `create_new`); (2) la papelera de Windows borra de forma definitiva los archivos que no caben en ella (comportamiento de `SHFileOperationW` con `NOCONFIRMATION`), la UI ya confirma antes; (3) el test de papelera deja dos entradas pequeñas (`agm46-papelera-unica.txt` y su carpeta) en la Papelera del usuario (no se vacía la papelera: es suya); (4) al caerse el helper a mitad de una operación, el resultado en disco es desconocido (el cliente lo dice); (5) el nombre del temporal `.agm-tmp-*` es visible para el vigilante (aparece y desaparece; no genera bucles, verificado).
- No se tocó `PROJECT-STATE.md`, ni panel/sesiones/`panel_view` (Dev 45).

## No verificado
- Papelera de Windows con volúmenes distintos de `C:` o con rutas largas (> 260), y archivos mayores que la papelera.
- Mover entre volúmenes reales (EXDEV): cubierto por pruebas directas de `cross_move` (copia + verificación + borrado, origen modificado a mitad) pero no con un montaje real distinto (p. ej. proyecto WSL que mueve a `/mnt/c` dentro de la misma raíz, imposible por confinamiento).
- NFR-1 absoluto < 300 ms y NFR-2/NFR-6 con la ventana en primer plano.
- UI, portapapeles de Windows (CF_HDROP), drag & drop: stories 47–49.

## Limpieza
Borrados al terminar: `C:\Users\angel\dev\dev46` (con `target\`), `dev46base` (con `target\`), `dev46bin`, `dev46-run`, `dev46-idle`, sockets/carpetas tmux `dev46*` y `/tmp/dev46*`; sin `%TEMP%\agm-*` míos pendientes; `target/` del worktree WSL borrado; sin procesos ni Monitors en segundo plano.
