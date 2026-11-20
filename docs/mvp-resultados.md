# Resultados de cierre del MVP (story 15)

Build release (`agm-app.exe`, sin ganchos de test) en la máquina de destino (S1), 2026-11-20. NFR-1..6 desde `C:\Users\angel\dev\agm-dev15` (`bench/results/*dev15*`); NFR-7 y el escenario MVP regenerados en la story 16 desde `C:\Users\angel\dev\agm-dev16` (`bench/results/agm-none-restore-dev16.json`). Cada cifra de la tabla se copia tal cual del JSON indicado en la columna «JSON» (p50/p95 redondeados al mismo nº de decimales que se muestran).

| NFR | Objetivo | Medido | Estado | JSON (`bench/results/`) |
|---|---|---|---|---|
| NFR-1 arranque | < 300 ms p50 | `startup.ps1` n=10, estado MVP 3 pestañas / 10 paneles: ventana p50 **200 ms** (p95 259); 1.er frame interno p50 189 ms (desde CreateProcess 241 ms); frío 273 ms | Pasa | `agm-none-startup-dev15-mvp10.json` (`p50`, `p95`, `int_first_frame_ms_p50`, `int_first_frame_from_cp_ms_p50`, `cold.window_ms`) |
| NFR-2/3 latencia | app < 10 ms; total ≤ 30 ms | `--bench latency` n=200 con `claude` en tmux: total p50 **14,3 ms** (p95 17,6), app p50 **9,6 ms** (p95 12,0; marginal, < 10 por poco), PTY 4,3 ms, 0 timeouts | Pasa (app marginal) | `agm-none-latency-dev15.json` (`total_p50/p95`, `app_p50/p95`, `pty_p50`) |
| NFR-4 RAM 10 paneles | < 150 MB | Private WS **111,8 MB** (56 procesos, `vmmem` aparte) | Pasa | `agm-none-ram-10-dev15-mvp10.json` (`private_ws_mb_p50`, `process_count`) |
| NFR-5 salida masiva | >= 60 fps, p99 < 16,7 ms | sin tmux: cat 176 fps / p99 6,6 ms; seq 149 fps / 6,2 ms; con tmux: cat 170 fps / 6,2 ms; seq 161 fps / 6,1 ms; 0 fallos | Pasa | `agm-none-throughput-{cat,seq}-{notmux,tmux}-dev15.json` (`fps_p50`, `p99_frame_ms_p50`) |
| NFR-6 CPU en reposo | < 1 % (n >= 3) | 6 `claude`, 5 min, n=3: **0 / 0,016 / 0,021 %** de un núcleo | Pasa | `agm-none-idle-dev15-claude6-run{1,2,3}.json` (`mean_pct_core`) |
| NFR-7 restauración | < 2 s con 10 paneles | `bench/mvp.ps1` (2 WSL + 1 Windows), 5 reaperturas: p50 **1466 ms** (p95 1499; muestras 1467 / 1507 / 1387 / 1351 / 1466); tras `kill-server` (reinicio de WSL simulado) **1324 ms**, 10/10 recreadas con `claude --continue` y 10/10 `claude` en marcha | Pasa | `agm-none-restore-dev16.json` (`p50`, `p95`, `recovery_ms`, `recovery_panes_with_claude`) |

## Escenario MVP (PRD §5) con `bench/mvp.ps1`
3 proyectos (2 WSL + 1 Windows, `C:\...\c` con cwd `/mnt/c/...`, como pide el PRD §5), 10 paneles `claude` (4+3+3), 5 reaperturas: 10/10 paneles con contenido, **mismos PID de panel** (sesiones vivas) y `state.json` idéntico en todas. Tras `tmux kill-server` del socket de prueba (no `wsl --shutdown`, hay sesiones del usuario): se recrean 10/10 sesiones con `claude --continue` y el recuento dentro de WSL (`bash -s`) da **10/10** `claude` en marcha (`recovery_panes_with_claude` = 10); si fueran < 10 el script termina con `FAIL`/exit 1 (autoprueba: `-InjectNoClaude` sustituye un panel por `sleep` y da 9/10, exit 1). En la story 15 este recuento estaba roto y guardaba 0; la cifra de NFR-7 que citaba aquel doc (1037 ms) no coincidía con su JSON y se sustituye por la de arriba (las medidas varían con la carga de la máquina: 1,0-1,5 s en las ejecuciones de la story 16, siempre < 2 s). Árbol (.gitignore 21 k, < 1 s) y el resto: stories 12-14 (docs/qa/12-14.md).

## Licencias y avisos
`cargo deny check` (licencias, bans, fuentes, avisos): **ok**. Sin GPL/AGPL/LGPL en el árbol. Los 8 avisos `unmaintained` de la línea base (yaml-rust, bincode, ttf-parser, rustybuzz, zvariant x2, zbus_names, chrono) son informativos, sin CVE; llegan por gpui-pre/syntect y se ignoran en `deny.toml` con motivo. Revisar al subir gpui-pre. `scripts/check.sh` ahora corre `cargo deny check` completo.

## Cambios de cierre
Feature `test-hooks` (AGM_TEST_SCRIPT, `--remote-file`) fuera del release normal; harness por PID y con errores como FAIL; `bench/mvp.ps1`; aviso de recuperación con pausa de 1,5 s (visible con `claude` real); log de recuperación no dice "viva" para sesiones inexistentes; log en una sola escritura (líneas entremezcladas); Hello fallido menciona `install-helper.sh`; techo de `read_file` del helper 16 MiB; los tests de helper real están `#[ignore]` (salen como «ignored» en `cargo test`, y `scripts/check.sh` los ejecuta con `--include-ignored`); `conpty_wsl::resize_y_eventos` tolerante.

## Pendiente / no verificado
- **Checklist PRD §4 y teclado real (Ctrl+P, teclas muertas, resaltado, rueda)**: no se pudo ejecutar; el escritorio de Windows está bloqueado (LockApp en primer plano) y `compat.ps1`/IME necesitan SendInput. Ejecutar al desbloquear: `compat.ps1 -Exe agm-app-hooks.exe` (con y sin `-Tmux`) tras `cargo build --release -p agm-app --features test-hooks`. Las stories 06 y 14 ya lo cubrieron en su día salvo lo condicionado.
- CPU del árbol Windows en ráfagas sobre carpetas ignoradas (~15-19 % de un núcleo mientras dura la ráfaga): sin cambios, a vigilar en v1.
- Arranque en frío real (tras reinicio) no medido; el "frío" del script es solo 5 s sin la app.
- Aviso de recuperación: pausa añadida, no se comprobó a ojo.
