# Story 40 — evidencias del Dev (shell por defecto y «Abrir Claude aquí», FR-27, S58/S60/S62)

Rama `worktree-agent-a53770d64cee698af`. Entorno: Windows 11, escritorio en uso (otra ventana delante, carga de host 4-20 % por otras compilaciones), copia de compilación propia `C:\Users\angel\dev\dev40` (borrada al final), build `--release --features test-hooks`, estado aislado, socket tmux `dev40t`, helper inexistente (no toca `hook.sock` real).

## Cambios
- `panes.rs`: `SHELL_CMD="bash"`; `cmd_for(kind, claude_cmd)` toma el comando de Claude de `WorkspaceConfig.cmd` (nunca de `Tab.cmd`); `restore(tab, claude_cmd, make)`; botón «Abrir Claude aquí» en la cabecera de los paneles bash y segunda acción en la banda de shell muerto.
- `tabs.rs`: `open_folder` crea pestañas con `Tab.cmd="bash"`; `open_claude_here()` = `split_pane(Horizontal, Claude)` (panel nuevo, nunca escribe en un shell); atajo `Ctrl+Shift+L`; paso de guion `claude` (test-hooks); `split_pane`/`restart_pane`/`restore` usan `cfg.cmd`.
- `agm-core`: pestaña por defecto de primer arranque = `bash`; `--open` = `bash` (`agm_ui::SHELL_CMD`); `empty::CLAUDE_HERE`. Las CLI efímeras (`--cmd`) y los estados v1 (`cmd="claude"`, `kind` ausente ⇒ claude) no cambian. Sin cambio de formato de `state.json`.
- No se tocaron `helper_client.rs`, `agm-tree`, `panel_view.rs` ni spawns de `Command`. No hay paleta de comandos en el producto: «paleta» se cubre con el atajo, la cabecera del panel y el estado vacío del shell muerto (la pantalla `NoProjects` solo ofrece «Abrir carpeta…»; no hay captura en `docs/qa/40/`).

## Tests
- WSL: `cargo test -p agm-core --lib` 236 OK (nuevos: `fixtures_v1_y_v11_cargan_sin_perdida`, `la_pestana_por_defecto_es_un_shell`, shell muerto sin `--continue` en `recover`); `cargo test -p agm-theme` OK (no_literals, NFR-8).
- Windows (`cargo.exe test -p agm-ui`): 40 OK (nuevos `panes::tests::comando_por_tipo_de_panel`, `un_shell_nunca_se_recupera_con_continue`).
- No ejecutados: `scripts/check.sh` completo, `cargo deny`, clippy.

## E2E real en Windows (`bench/dev40.ps1`, salida en `e2e-dev40.txt`)
| Fase | Resultado |
|---|---|
| A) `--open /tmp/dev40proj`, estado limpio | `tmux list-panes`: solo `dev40proj-0 cmd=bash cwd=/tmp/dev40proj`; ningún `claude` |
| B) paso `claude` (= «Abrir Claude aquí») | 2º panel `dev40proj-1 cmd=claude cwd=/tmp/dev40proj`; el bash sigue intacto (mismo PID) |
| C) reinicio de la app, sesiones vivas | mismos PID de ambos paneles; log «sesion viva; se reengancha» |
| D) `tmux kill-server` + reinicio | `dev40proj-0`: `bash` sin `--continue` («se crea de nuevo (`bash`, sin --continue)»); `dev40proj-1`: `claude --continue` («se recrea… con `claude --continue`») |

## NFR (base = a53b101, new = rama; alternados, `bench/gate38.ps1`, escritorio ocupado)
| NFR | base | new | Δ |
|---|---|---|---|
| NFR-2 `--bench latency` n=200 ×3, app p50 (ms) | 1,187 / 1,206 / 1,143 | 1,103 / 1,222 / 1,280 | media 1,179 → 1,202 (+0,02 ms; límite +1 ms; absoluto < 10 ms OK) |
| NFR-2 app p95 (ms) | 5,49 / 5,82 / 4,03 | 4,63 / 5,34 / 6,75 | ruido de carga |
| NFR-1 externo «ventana que responde», p50 ×3 rondas de 10 (ms) | 362 / 642 / 354 | 314 / 314 / 336 | new no peor que base |
| NFR-6 idle 5 min ×3, media % núcleo | 0,059 / 0,124 / 0,107 (media 0,097) | 0,086 / 0,048 / 0,073 (media 0,069) | −0,03 pt (límite +0,1; < 1 % OK) |

Salvedades: (1) el NFR-1 absoluto salió ~315-360 ms, por encima de 300 ms, tanto en base como en new: con carga de host 14-20 % y otras compilaciones; esta medición es el tiempo externo CreateProcess→ventana, no `warm_ready` interno, y NO es concluyente para el límite absoluto (solo para la diferencia, que es nula). (2) Las pruebas de rendimiento usan `--cmd bash --no-tmux` (camino efímero, idéntico en base y new), no 6 `claude` reales; NFR-6 con 6 `claude` y NFR-2 con ventana en primer plano quedan pendientes (escritorio ocupado). (3) NFR-4/7 no medidos (el cambio no añade paneles ni memoria).

## No verificado
- Clic físico en el botón de la cabecera y `Ctrl+Shift+L` con teclado real (se ejercitó el mismo `open_claude_here` por el paso de guion). Sin captura visual de la cabecera ni de la banda.
- Layout v1.1 mixto restaurado en la app real (cubierto por test de modelo y por la fase C/D con un shell + un claude).
- `scripts/check.sh` completo, cargo deny, clippy.
