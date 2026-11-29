# bench/ - scripts de medición (PowerShell, Windows)

Sirven para cualquier candidato (GPUI, Tauri, Windows Terminal...). Se ejecutan **en Windows** (Windows PowerShell 5.1 basta)
desde la copia sincronizada: `scripts/sync-win.sh bench` copia esto a `C:\Users\angel\dev\agm\bench`; los JSON se
escriben en `C:\Users\angel\dev\agm\bench\results` y **`sync-win.sh` los trae de vuelta** a `spike/bench/results/`
(ejecutar `scripts/sync-win.sh bench` de nuevo al terminar; el rsync es bidireccional solo para `results`).

Desde WSL: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File 'C:\Users\angel\dev\agm\bench\<script>.ps1' <args>`.

Convenciones: formato JSON del README del spike (`{candidate, route, scenario, unit, samples, p50, p95, notes}` + campos extra),
percentiles por **interpolación lineal** (como numpy), un archivo por escenario `<candidate>-<route>-<escenario>[-<variante>].json`.
Las ventanas aparecen en el escritorio: los scripts cierran lo que lanzan (matan el árbol; nunca tocan ventanas que ya existían).

| Script | Qué mide |
|---|---|
| `common.ps1` | Funciones comunes (árbol por PPID, memoria, CPU, ventanas, JSON). No se ejecuta solo. |
| `startup.ps1` | Arranque: 1 "frío" + N (10) "templados" |
| `ram.ps1` | Working Set y Private Working Set del árbol, tras 60 s en reposo |
| `idle.ps1` | CPU media del árbol, N minutos (5) |
| `wt.ps1` | Línea base Windows Terminal (startup/ram/idle/throughput) |
| `run-tauri.ps1` | Orquesta todos los benchmarks de Tauri |
| `wt-throughput.sh` | Lo que corre dentro del panel WT (cat 100 MB / seq) |
| `shot.ps1` | Captura PNG de la ventana principal de un proceso (DPI-aware) |
| `visual.ps1` | Verificación visual de `claude`: conduce `spike-gpui` (a/b) o `spike-tauri` con un fichero de comandos (`--remote-file`), captura PNG en cada momento, cierra la ventana y lista procesos que quedan |
| `altscreen.ps1` | Pantalla alternativa con/sin tmux: `less` + volcado de `ALT_SCREEN` y del texto (modo `--bench remote` de GPUI) |
| `idle-breakdown.ps1` | CPU en reposo por nombre de proceso (diagnóstico de `idle.ps1`) y contadores de lecturas/paints de GPUI (`AGM_STATS=1`) |
| `gate19.ps1` | e2e de la story 19 (build `--features test-hooks`, sockets `dev19e*`): cierre de pestana con 3 paneles (kill en vuelo/nombres/huerfanas/ventana), reintento de `pending-kill.json`, arrastre de raton REAL que acaba fuera (`pane_in_mode`=0), InputGate con teclado real y ganchos. Las pruebas con inyeccion comprueban escritorio desbloqueado y libre |
| `gate20.ps1` | e2e de la story 20 (build `--features test-hooks`, sockets `dev20e*`, `AGM_STATE_DIR`/`LOCALAPPDATA` de prueba): `hooks` (fuzzy `cancion`/`canción`, texto IME desviado a la paleta sin llegar al terminal, `treeopen` de subcarpeta), `kbd` (teclado REAL con 040A y 080A: Ctrl+P a readline/`cat -v`, Ctrl+Shift+P abre, teclas muertas y AltGr dentro de la paleta, Ctrl+P con foco en el árbol) y `viewer` (visor enfocado: sin fuga a tmux; AvPág/Fin; capturas). Comprueba escritorio libre y primer plano por PID |
| `gate34.ps1` | e2e de la story 34 (edición ligera; build `--features test-hooks`, socket `dev34s`, `AGM_HELPER_BIN` = helper del worktree aislado): `crlf` (Windows-1252+CRLF, WSL y Windows, solo cambian los bytes editados), `noedit` (hash idéntico), `conflict` (cancelar/recargar/sobrescribir), `dirty`/`exit` (cerrar, pestaña, otro archivo, ventana), `eol` (mezclados y no representable), `ime`/`keys` (WM_CHAR y WM_KEYDOWN con `PostMessage`, sin teclado físico: sin fuga a tmux), `perf` (1 MB: apertura, fotograma al teclear) y `shot` (capturas). Funciona con el escritorio bloqueado |
| `dev29.ps1` / `run29.sh` / `hook29.sh` / `mk29repos.sh` / `real29.py` | story 29 (panel global): arranca `agcia` (build `--features test-hooks`, socket `dev29t`, helper del worktree AISLADO con `AGM_HELPER_BIN`), genera estados con hooks de prueba por el cliente `agm-helper hook` del socket aislado (`hook29.sh`, nunca el `hook.sock` real), capturas con PrintWindow (sin entrada), CPU del árbol (`dev29.ps1 -Cmd cpu`) y `claude` real (Haiku) con `CLAUDE_CONFIG_DIR` temporal (`real29.py`) |
| `gate22.ps1` | puerta A10 de la story 22 (fuente del terminal): NFR-1 (`startup`), latencia `--bench latency` Cascadia vs Nerd Font (`latency`), RAM (`ram`) y captura de glifos Powerline/Nerd (`glyph`, solo con escritorio libre), siempre con binarios `-Base`/`-New`, estado de prueba y sockets `dev22*` |
| `gate36.ps1` | mediciones de la story 36 (`-What latency`, `idle`, `startup`, `cat`): `--bench latency` n = 200 con base/new alternados (+ `-Control`: mismo binario con `AGM_FLWAIT=0`), `idle` n = 3 alternado, `startup` templado, `cat` 100 MB (NFR-5, con campo `stalls`). Estado de prueba y sockets `dev36*`; anota la carga del host y si la ventana estaba delante |
| `dev38.ps1` / `gate38.ps1` | story 38 (barra de título propia): `dev38.ps1` arranca `agcia` (build `--features test-hooks`, estado `dev38-in`, socket `dev38t`, helper AISLADO `/tmp/dev38/agm-helper`; `AGM_TITLEBAR=native` = reversa) y comprueba el comportamiento de ventana SIN entrada física: mensajes a NUESTRA ventana (`WM_NCHITTEST` en barra y 8 bordes, `WM_NCMOUSEMOVE`/`WM_NCLBUTTONDOWN` para hover/pulsado, `WM_ACTIVATE` para inactiva, `SC_MAXIMIZE`/`SC_RESTORE`/`SC_CLOSE`/`SC_KEYMENU`), geometría (ventana/cliente/marco DWM/área de trabajo) y capturas con `PrintWindow`. `gate38.ps1` = `gate36.ps1` con sockets `dev38*` (NFR-1/2/6, base/new alternados) |
| `cierre37.ps1` / `ram1-37.ps1` / `cap37.ps1` / `cap37.sh` | story 37 (cierre de v1): `cierre37.ps1 -What mvp|startup|ram|idle|clean` repite NFR-7/1/4/6 con el escenario del MVP (3 pestañas/10 `claude`, 6 `claude` para idle) sobre un release SIN ganchos; `ram1-37.ps1` = RAM con 1 panel (bisección de regresiones); `cap37.ps1` (+ `cap37.sh prep|feed|clean` en WSL) captura las 15 pantallas con `PrintWindow`, helper aislado con HOME falso y `claude` de mentira (no lista sesiones reales). Sin entrada física |
| `fgkeep.ps1` | mantiene la ventana de agcia en primer plano durante una medición (solo si el usuario lleva ≥ 8 s sin tocar nada). Sin ella una ventana inactiva queda limitada por GPUI a 30 fps / ~33 ms («modo lento») |
| `cold.ps1` | NFR-1 en FRÍO REAL: ejecutar tras reiniciar Windows (instrucciones en la cabecera); 1 frío + 10 templados, estado de prueba |
| `nfr7.ps1` | NFR-7 hasta que `claude --continue` está listo (N paneles tmux propios, socket `dev36n`) |
| `qa31-app.ps1` / `qa31-e2e.py` / `qa31-histwatch.ps1` / `qa31-shot.ps1` / `qa31-idle.ps1` | QA story 31 (toasts): instancia AISLADA (build `--features test-hooks`, tmux `qa31t`, helper `/tmp/qa31/helper-wrap.sh`, `CLAUDE_CONFIG_DIR` temporal), `claude` real que pide permiso/AskUserQuestion, historial de toasts de Windows (`ToastNotificationManager.History`) sondeado cada 40 ms, captura solo de la esquina del aviso y NFR-6 con `idle.ps1`. Sin entrada de usuario; `fg` solo si el usuario lleva ≥ 8 s sin tocar nada |

## Selección del candidato (ram.ps1 / idle.ps1)
- `-Exe <ruta> -ArgList a,b,c`: lanza el exe, mide, lo cierra (salvo `-KeepRunning`).
- `-Name <proceso>` (sin `.exe`): **adjunta** al proceso más reciente con ese nombre (la app ya abierta por el usuario).
- `-RootPid <pid>`: adjunta a ese pid.
- `-NewProcName WindowsTerminal`: para lanzadores (`wt.exe`): raíces = procesos con ese nombre creados tras el lanzamiento.
- `-ExeNames`: nombres de exe para localizar `msedgewebview2` por `--webview-exe-name=` (con `-Exe` se deduce solo).
- Etiquetas: `-Candidate gpui -Route a -Terminals 6 -Variant claude`.

El árbol = raíces + descendientes por PPID **recursivo** (conhost, OpenConsole, wsl.exe, ...) + procesos `msedgewebview2`
localizados por `--webview-exe-pid=<pid>`/`--webview-exe-name=<exe>`/`--user-data-dir` compartido (a veces no cuelgan por PPID).
`vmmem`/`vmmemWSL` se reportan **aparte** (`vmmem_mb`): es la VM de WSL con tmux+claude, común a todos los candidatos.
Cifra de referencia = suma de **Private Working Set** (`PROCESS_MEMORY_COUNTERS_EX2`); el Working Set suma páginas compartidas varias veces.

## Ejemplos
```powershell
# RAM con 6 y 10 terminales (la app GPUI ya lanzada por el orquestador con N terminales claude):
.\ram.ps1  -Name spike-gpui -Candidate gpui -Route a -Terminals 6  -Variant claude
.\ram.ps1  -Exe C:\...\spike-gpui.exe -ArgList '--terminals','10','--cmd','claude' -Candidate gpui -Route a -Terminals 10 -Variant claude
# CPU en reposo 5 min con 6 claude:
.\idle.ps1 -Exe C:\...\spike-gpui.exe -ArgList '--terminals','6','--cmd','claude' -Candidate gpui -Route a -Variant claude-6 -Minutes 5
# Arranque externo (la app escribe su JSON interno en -ReadyFile; la ventana se detecta por MainWindowHandle que responde):
.\startup.ps1 -Exe C:\...\spike-gpui.exe -ArgList '--bench','startup','--out','C:\tmp\su' -ReadyFile C:\tmp\su\gpui-a-startup.json -Candidate gpui -Route a
# Windows Terminal:
.\wt.ps1 -Scenario startup | ram -Panes 6|10 -Cmd claude | idle -Panes 6 -Cmd claude | throughput
# Tauri, todo:
.\run-tauri.ps1 -What all
```
Antes de cada medición con tmux conviene `wsl.exe -d Ubuntu -- tmux -L agm kill-server` (los scripts de Tauri/WT ya lo hacen).

## Detalles y límites
- **startup.ps1**: `samples` = tiempo externo Stopwatch desde justo antes de `Process.Start` (CreateProcess) hasta ventana visible
  de nivel superior que responde a `SendMessageTimeout` (con `-WindowClass` para lanzadores como wt.exe se busca una ventana nueva de esa clase).
  `ready_ms` = además la app escribió su JSON (`-ReadyFile`) o apareció `-ReadyMarker`; el JSON interno (QPC desde `main`) se agrega en
  `internal_*`. **Frío**: 1 arranque tras `-ColdIdleSeconds` (30) sin el candidato; **no se vacía la caché de ficheros** (requiere admin/reinicio:
  la sesión no es administrador), así que "frío" aquí es de DLL/WebView2 "enfriados" por inactividad, no tras reinicio. Documentado como limitación.
  Los 10 "templados" son sucesivos, cerrando el candidato y esperando 1,5 s entre ellos.
  La ventana "responde" puede aparecer **antes** de pintar contenido (ver `internal_first_frame_ms` si la app lo reporta).
- **idle.ps1**: CPU = tiempo de kernel+usuario (`GetProcessTimes`) del árbol, 1 muestra/s; `samples` = % de **un** núcleo lógico por ventana de 10 s;
  `mean_pct_system` = sobre los 20 núcleos lógicos (estilo Administrador de tareas). No mide GPU ni wakeups (PresentMon/xperf no están instalados).
  El criterio del brief ("< 1 %") es ambiguo respecto a la base: se reportan ambas.
- **wt.ps1**: `-w spike` abre ventana nueva con nombre; paneles en rejilla 3x2 (6) / 5x2 (10) con `split-pane`; cada panel
  `wsl.exe -d Ubuntu --cd <repo> tmux -L agm -f agm.conf new -A -s wt-<n> [claude]`. Al terminar se mata solo el `WindowsTerminal.exe` nuevo.
  WT no expone latencia interna ni frames/p99: solo tiempo total de throughput medido con `date +%s%N` dentro de bash.
- Concurrencia: hay otro Dev midiendo GPUI en la misma máquina; las mediciones sin coordinar se contaminan mutuamente (CPU/GPU/WSL).
  Repetir las críticas (RAM, idle) con la máquina en calma antes de decidir.
- **Pasar listas (`-ArgList a,b,c`) desde WSL**: `powershell -File x.ps1 -ArgList a,b,c` entrega UNA sola cadena; usar `powershell -Command "& 'x.ps1' -ArgList 'a','b','c'"` (así entran como array). Con `-File` las apps arrancaban con los valores por defecto sin avisar.
- `idle.ps1` (corregido 2026-11-18): la versión anterior daba siempre 0 % con árboles de varios procesos. `wt.ps1`: `Kill-Tmux` ya no falla cuando no hay servidor tmux (stderr de wsl.exe se trataba como error terminante).
- NFR-7: `startup.ps1` **sin** `-KillTmux` con las sesiones tmux ya creadas; `spike-gpui --bench startup --terminals 10` reporta `all_content_from_cp_ms` (último terminal con contenido).

## Ganchos de test (story 15)
`--remote-file` y `AGM_TEST_SCRIPT` (usados por `compat.ps1`, `visual.ps1`, `altscreen.ps1`, `ime-test.ps1` y los QA) solo existen si
AGCIA (paquete `agm-app`, ejecutable `agcia.exe` desde la story 17) se compila con la feature `test-hooks`: `cargo.exe build --release -p agm-app --features test-hooks`. El build release normal
(`startup/ram/idle` y el binario de uso diario) no los incluye. Desde la story 86 tampoco incluye el arnés de medición del
terminal: `--bench latency`, `--bench throughput` (`--n`, `--out`, `--reps`, `--file`, `--variant`) y las sondas `Probe`/`Tput`
de `paint` (`crates/agm-ui/src/term_view/bench.rs`) solo existen con `--features test-hooks`; los scripts que los usan
(`latencia`, `throughput.ps1`, `gate36/38/45…`, `s83-*`) deben apuntar (`-Exe`/`-Base`/`-New`) a un `agcia.exe` compilado con
`cargo.exe build --release -p agm-app --features test-hooks`. Sin la feature, `--bench` se acepta pero se ignora. Las capturas (`shot.ps1`) se hacen por PID
(`-ProcessId`) y `compat.ps1` cuenta como FAIL cualquier excepción o error no terminal; `startup.ps1` sale con código 1 y `FAIL:`
si algún arranque no produce ventana que responda.

## Aislamiento del estado y del log (story 16)
`compat.ps1`, `ime-test.ps1` y `mvp.ps1` lanzan la app con `AGM_STATE_DIR` y `LOCALAPPDATA` de prueba (`%TEMP%\agm-test-compat|ime`, o `-Dir` en `mvp.ps1`), de modo que ni `state.json` ni `%LOCALAPPDATA%\agm\logs\agm.log` reales se tocan; `compat.ps1` imprime el SHA256 del log real y falla si cambia, y exige un `agcia.exe` compilado con `--features test-hooks` (comprueba que contiene `AGM_TEST_SCRIPT`). `mvp.ps1` usa el escenario PRD §5 (2 proyectos WSL + 1 Windows), cuenta los `claude` tras recuperar dentro de WSL (`bash -s`) y sale con exit 1 si son < 10 (`-InjectNoClaude` lo autoprueba). Los JSON de `bench/results` están en `.gitignore`; los citados por `docs/mvp-resultados.md` se añaden con `git add -f`.

`focus.ps1` (compartido por `compat.ps1` e `ime-test.ps1`): localiza la ventana por PID (EnumWindows) y fuerza el primer plano con `AttachThreadInput` + `BringWindowToTop`/`SetForegroundWindow`/`SwitchToThisWindow` con reintentos; si no lo logra, falla con diagnóstico (ventana en primer plano) en vez de inyectar a ciegas. `compat.ps1` calcula la posición de las celdas con `GEOM=` del dump (origen, celda y padding del terminal: ya no ocupa toda la ventana por la barra de pestañas y el árbol de ficheros).
