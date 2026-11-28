# Story 81 — notas de Dev para QA

Rama `worktree-agent-a9562abb86aa26093`. Alcance: STAT aditivo, `TmuxOp::Cwd`, `HelperClient/HelperPool::stat/cwd`, `LinkResolver`.

## Qué se hizo
- `agm-proto`: `STAT_REQ 0x13` / `STAT_DATA 0x93`, `FEATURE_STAT`, `StatReq/StatItem/StatData`, `TmuxOp::Cwd` (`{"op":"cwd"}`),
  `tmux_scroll_args` para `Cwd` (`display-message -p -t =<s>: '#{pane_current_path}'`), `parse_tmux_cwd`. `PROTO_VERSION` = 1.
- `agm-helper/src/stat.rs`: `metadata` (sigue symlinks) en un hilo de E/S; otro responde en <= 2 s (`ERROR timeout`); `busy` con > 4
  en curso (la plaza la conserva el hilo de E/S colgado); `invalid` con > 64 rutas, no absolutas, NUL o > 4096 bytes.
  `tmux.rs`: para `Cwd` antepone `\t$HOME` (`<cwd>\t<home>`).
- `agm-core`: `HelperClient::stat`, `HelperPool::stat/cwd` (`tree.rs`; también el enrutado de `Msg::StatData` por id),
  `ScrollRoute::cwd` + `cwd_for_session` + `CwdFn` (`tmuxscroll.rs`), `linkcheck.rs` (`LinkResolver`, `Backend`: `HelperBackend`
  [helper nuevo / respaldo `READ_FILE{max:0}`], `LocalBackend` [`fs::metadata` con tope 2 s]).

## Decisiones / desviaciones a revisar
1. `TmuxOps::cwd` vive en `agm-ui/src/term_view.rs` (archivo de la 82): NO se tocó. Se deja `ScrollRoute::cwd_for_session(sesión)
   -> CwdFn` (mismo patrón que `for_session`); la 82 añade el campo `cwd: CwdFn` a `TmuxOps` y lo cablea en `agm-app/main.rs`.
2. `mod linkcheck` es `pub mod linkcheck;` (el resto de `lib.rs` es `pub mod`; la 82 vive en otro crate).
3. Entrada del resolvedor: tipo propio `Variant{anchor: Abs|Home|Cwd|Root, path}` en orden de prioridad (no se dependió de
   `termlink::Resolved` de la 80, que no existe aún). El cwd se pide ANTES de concretar rutas, por eso las variantes relativas
   llegan sin resolver y las ancla el trabajo. La 82 hace el mapeo `Resolved -> Variant`.
4. Sin cwd (R56 / sin tmux) las variantes `Cwd` y `Home` se saltan (solo raíz). En modo degradado por `wsl.exe` el cwd llega con
   `$HOME` vacío (`~` no se resuelve). Un helper con `tmux` pero sin `Cwd` (`ERROR invalid`) NO reintenta por `wsl.exe` (según S193).
5. Si el backend falla (helper caído, tope), las rutas se cachean como «no existe» 3 s (no queda `Pending` eterno).
6. Con helper antiguo solo se sondean los primeros 4 candidatos (y se para en el primero que existe); el resto cuenta «no existe».
7. `ready(seq)` se invoca DESDE EL HILO DE FONDO y solo si el trabajo es el vigente (`seq == latest`); la 82 hace `cx.spawn`.
8. Fallo corregido en pruebas: `tree.rs` (enrutado por id de la lectura) no conocía `Msg::StatData`; sin esa línea la respuesta se perdía.

## Verificación hecha por Dev
- WSL: `cargo test -q -p agm-core -p agm-proto -p agm-helper --lib --tests` OK (`tmux72::arrastre_al_fondo...` falló UNA vez bajo
  carga en paralelo y pasa en solitario: no toca nada de la 81). `cargo deny check` OK. clippy sin avisos nuevos en lo tocado.
- Helper propio del worktree, `spawn_isolated`, tmux `-L agm-d81-t` / `-L agm-d81-t2` (`crates/agm-core/tests/link81.rs`):
  tipos/orden/symlink/FIFO/límites; cwd + `$HOME`; resolvedor de extremo a extremo (gana el cwd; carpeta; inexistente).
- Compatibilidad: helper ANTERIOR construido desde `0b92a81` (`AGM_OLD_HELPER_BIN=<ruta>`): `stat` -> `Old` sin enviar trama, respaldo
  `READ_FILE{max:0}` clasifica archivo/carpeta/inexistente, `Cwd` -> `invalid` -> solo raíz; helper nuevo con cliente antiguo OK.
  Sin la variable, ese caso se salta CON aviso.
- Windows (`AGM_WIN_DST=/mnt/c/Users/angel/dev/agm-d81`): `cargo test -p agm-core --lib linkcheck` OK (incluye `LocalBackend` con
  `fs::metadata` real y `model::to_windows`). Copia y `target\` borrados.

## No verificado (para QA, solo si lo consideras de riesgo)
- Helper INSTALADO del usuario y ruta en `/mnt/c` por `wsl.exe` real (no se reinstaló ni se tocó, por regla).
- `scripts/check.sh` completo (compila todo el workspace en Windows; solo se comprobó `agm-core`).
- Rendimiento: fuera de alcance (solo la 83).
