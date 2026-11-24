# Dev 50 — cierre v1.1 (informe)

Rama `worktree-agent-a466f97f1082a80b8`. Cifras y checklist completos en `docs/v1-1-resultados.md`.

## Hecho
- **A. Deudas:** QA 49 D1 (`vendor/gpui-pre-windows/src/window.rs`: `take()` si falla `PostMessageW`; parche regenerado contra upstream 0.3.12, el diff solo cambia ese bloque); QA 44 D1 (sin pista en «Abrir carpeta…») y D2 (`///` de `win_state` movido junto a su `fn`); QA 39 D2 (`no_console_window.rs`: `#[cfg(test)]` sangrado salta solo su elemento, alias `Command as X` y `Command::new (` detectados, 4 aserciones nuevas; sin falsos positivos nuevos en `crates/*/src`). QA 45b obs (nombre truncado): **no** trivial, a backlog.
- **Hallazgo:** `qa48` (QA 48 + fix `98ab957`) no estaba en master; fusionado en esta rama (merge limpio `c1983d8`).
- **B. e2e QA 48 D1:** `bench/e2e48.ps1` escenario `S` (`-Only S`), ratón/teclado reales, helper de la rama: cortar en WSL `symd/{real.txt, lnk→real.txt}` y pegar en un proyecto Windows. S1 llega `real.txt`, S2 el enlace no se copia, S3 el origen WSL se conserva entero (carpeta, archivo y enlace), S4 el aviso dice «Se omitió 1 enlace simbólico … el origen se conserva». **4/4 OK**. Captura `docs/qa/50/S-symlink-corte.png`.
- **C. Mediciones (S84):** base v1 `cd98107` vs rama, release sin ganchos, copias separadas, alternados. NFR-1 +7,8 ms (ruido), NFR-2 +0,015 ms (**D5 no persiste, sin bisección**), NFR-6 0,016–0,026 % (v1: 0,052–0,068), NFR-7 1386 vs 1361 ms, NFR-10 −1,4 MB; **NFR-4 absoluto 195 MB = Marginal** (v1 en el mismo momento 196,7: deriva del host, no regresión). `noconsole`: cold 0, killhelper 0. No medido: listado árbol WSL 21 k. Host y ventana: ver doc.
- **D.** `docs/v1-1-resultados.md` (FR-27…35 por story, NFR antes/después, defectos, checklist manual con reinstalar helper; no lo reinstalé).
- **Pruebas WSL:** `agm-core --lib` 306 ok (5 ign.), `agm-ui --lib` 51 ok, `no_console_window` 2 ok. Las pruebas Windows de `agm-ui` no se repitieron (solo se compiló release).

## Limpieza (E y propia)
Borrados: `C:\Users\angel\dev\{dev50,dev50base,dev50-mvp,dev50-run,dev50-shots,dev39-in}` (con `target\`), `%TEMP%\agm-v1-idle`, `/tmp/dev50*`, `/tmp/dev24i`, `/tmp/dev39*`, `/tmp/dev48`, mis sockets tmux (`dev50m`, `dev24i`, `dev39t`, `dev48e`; sesiones de prueba muertas con `kill-server`), 261 directorios `/tmp/agm-iso-*`/`agm-test-*` de más de 1 h sin archivos abiertos (lsof; quedan 10 de un proceso reciente) y 206 sockets de `/tmp/tmux-1000` huérfanos de más de 1 h (agmbad/agmdead/agmtest/dev*/qa*…). `%TEMP%\agm-*` de Windows: no había. **No tocado:** socket `agm`, `default`, `~/.local/bin/agm-helper`, AGCIA del usuario. **Quedan 3 servidores tmux vivos** `agmlive879756/904946/942646` (de un `cargo test` antiguo, 01:5x); el clasificador de permisos me denegó matarlos: `tmux -L agmlive<pid> kill-server` los quita. En `C:\Users\angel\dev\` hay mucho residuo antiguo de otras stories (`dev24-*.png`, `qa29-*`, `res`, `shots`…) que no es mío y no borré.

## Backlog
Ver `docs/v1-1-resultados.md` §3.
