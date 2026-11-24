# Informe del Dev — story 43 (almacén de carpetas: favoritas y recientes, núcleo sin UI)

Rama `worktree-agent-a529d863f2875c590` (base `b07705a`, story 39 fusionada). FR-29/30 (núcleo), S57/S64.

## Qué se hizo
- `agm-core::folders` (nuevo, puro + almacén):
  - `key(origin)` = `to_wsl` con minúsculas ASCII solo bajo `/mnt/<unidad>/` (sin caracteres de control). `C:\x`, `c:\X` y `\\wsl$\…\mnt\c\x` dan la misma clave; en Linux se distingue mayúsculas.
  - `FolderBook` (puro): `touch` (MRU, sin duplicados, tope 10, la grafía más reciente gana), `pin`/`unpin`/`is_favorite` (favoritas fuera del tope; una favorita sigue en recientes), `remove_recent`, `clear_recents`; `parse` tolerante (ruta inválida/duplicada/sin texto se descarta; ilegible = `Bad`; `version` > 1 = `Newer`).
  - `FolderStore`: carga `<state_dir>/folders.json` (`{version:1, favorites:[{path}], recents:[{path, at_ms}]}`); ilegible ⇒ vacío + `folders.json.bad[.n]`; versión mayor ⇒ vacío, solo lectura y el fichero NO se toca. Guardado en un hilo de fondo creado en el primer guardado, que bloquea en `recv` (sin temporizadores) y fusiona ráfagas (escribe solo lo último); `flush()` para pruebas.
  - Existencia: `ExistCache::check` (caché 30 s): unidades de Windows con `fs::metadata` (solo `cfg!(windows)`), el resto en UN lote `wsl.exe --exec sh -c 'for p; do [ -d "$p" ] …' sh <rutas…>` (rutas como argv separados). Si el lote falla se da todo por existente y no se cachea (no se atenúa nada). Rutas inválidas ⇒ `false`.
- `state::write_atomic(dir, nombre, bytes)` (tmp + `sync_all` + `rename`) extraído de `state::save` y compartido; `free_bad_path_for` generalizado. `state::save` conserva comportamiento (tests previos verdes).
- `Workspace::find_open` / `Workspace::open_or_focus` (modelo): activa la pestaña existente por clave o abre.
- Ganchos mínimos en `agm-ui/src/tabs.rs` (story 40 toca ese fichero): campo `WorkspaceConfig.folders: Option<Arc<FolderStore>>`; `f.touch(path)` tras `open_folder` con éxito (no al restaurar, no si falla `check`); `WorkspaceView::open_or_focus` (para la 44) y la acción de pruebas `openfocus:` (test-hooks). `agm-app/main.rs`: el almacén solo se crea si la sesión persiste (`persist_dir`), es decir, no en CLI efímeras ni con `--no-term`.
- Bench: `bench/e2e43.ps1` (e2e), `bench/gate43.ps1` (copia de gate38 con sockets `dev43*`), `bench/idle43.ps1` (NFR-6 con 6 `claude` y base/new alternados, socket `dev43i`).

## Verificaciones
| Comprobación | Resultado |
|---|---|
| WSL `agm-core --lib -- --include-ignored` | 255 OK (14 nuevos de `folders`, 1 de `open_or_focus`, 1 de `write_atomic`) |
| WSL helper/proto/tree, `dead_pane`, `qa24_respawn`, `panel_driver`, `tree_order_prop`, `no_console_window`, `agm-theme` (NFR-8/9) | OK |
| `cargo clippy -p agm-core --all-targets` | 0 avisos en ficheros nuevos/tocados (corregido uno de `folders.rs`) |
| `cargo deny check` | advisories/bans/licenses/sources OK |
| Windows (`cargo.exe`): `agm-core --lib` (238 + 14 ignorados), `tree_order_prop`, `no_console_window`, `agm-ui` (39), `agm-theme`, `agm-git`, `agm-tree` | OK |
| Windows `wsl_hostile` | 12/12, incluido el nuevo `lote_de_existencia_con_rutas_hostiles_no_ejecuta_nada` (espacios, comillas, `$()`, backticks, `;`, `\`, ñ/日本, `-n`, glob, UNC `\\wsl$`) con `wsl.exe` real: aciertos y 0 centinelas |
| Corte de escritura | `corte_de_escritura_no_trunca_folders_json` y `write_atomic_…`: el temporal bloqueado o a medias no toca el fichero válido |
| e2e `bench/e2e43.ps1` (build release `--features test-hooks`, Windows+WSL real; `docs/qa/43/e2e43.txt`) | TODO OK: abrir A,B, enfocar A (sin duplicar pestaña), carpeta WSL, inexistente (no entra) ⇒ recientes `[wsl, A, B]`; reinicio sin script deja `folders.json` idéntico (restaurar no cuenta); corrupto ⇒ arranca, `.bad`, nuevo válido; versión 9 ⇒ arranca y queda byte a byte igual, sin `.bad` |
| `scripts/check.sh` | No ejecutado entero (su paso de sync/build de Windows usa la copia por defecto `agm`); se ejecutaron por separado todos sus pasos equivalentes (arriba) |

## Cifras NFR (base `b07705a` vs nuevo, release, alternados; host con carga 5–50 % por otros agentes; la ventana NO estaba delante: «otra-ventana-delante»)
| Puerta | Base | Nuevo | Δ | Umbral |
|---|---|---|---|---|
| NFR-2 `--bench latency` n=200 × 5 rondas, app p50 (ms) | 1,297 1,243 1,235 1,502 1,246 (mediana 1,246) | 1,195 1,248 1,229 1,212 1,197 (mediana 1,212) | −0,03 | < 10 ms, ≤ +1 ms: cumple |
| NFR-1 `startup` templado, 5 rondas × 10, p50 por ronda (ms) | 307 309 332 320 319 (mediana 319) | 307 314 325 319 341 (mediana 319) | 0 | Δ ≤ 5 ms: cumple; ver nota |
| NFR-6 idle 6 `claude`, 5 min, n=3, media % de núcleo | 0,047 0,036 0,047 (media 0,043) | 0,068 0,062 0,036 (media 0,056) | +0,012 pt | < 1 %, Δ ≤ 0,1 pt: cumple |

Nota NFR-1: el valor ABSOLUTO (~319 ms de ventana, 330–350 ms «ready») supera 300 ms en AMBOS binarios (base incluido): es deriva del host de esta sesión (mediciones anteriores de la serie, ~170 ms), no atribuible al cambio (Δ = 0 ms). Debe repetirse con el host quieto para validar el umbral absoluto.

## Decisiones / observaciones
- `at_ms` no se usa para el orden en memoria (el orden de la lista es el MRU); solo desempata al leer ficheros editados a mano.
- Favoritas: tope defensivo de 500 al leer.
- La UI de la story 44 debe llamar a `WorkspaceView::open_or_focus` y a `FolderStore::{pin,unpin,remove_recent,clear_recents,snapshot}`; el almacén es `Option` porque no existe en sesiones efímeras (la UI debe ocultar/ignorar el menú de listas en ese caso).
- No se tocó `state.json` ni `PROJECT-STATE.md`.

## No verificado
- NFR-1 absoluto < 300 ms (host cargado; ver nota) y NFR-2/NFR-6 con la ventana en primer plano (aquí otra ventana delante).
- Guardado «no bloquea el hilo de UI»: por diseño (hilo propio, envío por canal) y por 200 toques en ráfaga en test, sin medir el frame durante un guardado real.
- Archivos en red/UNC no `wsl$` (se tratan como ruta inválida si `to_wsl` los rechaza).
- `scripts/check.sh` íntegro (se hicieron sus pasos por separado).
- Windows con clippy (solo se pasó clippy de `agm-core` en WSL).

## Limpieza
Borrados al terminar: `C:\Users\angel\dev\dev43` (con `target\`), `dev43bin` (ejecutables base/new/hooks), `dev43-run`, `dev43-idle`, `dev43-e2e`, sockets/carpetas tmux `dev43*` y `/tmp/dev43*`; sin `%TEMP%\agm-*` míos pendientes. `target/` del worktree WSL borrado.
