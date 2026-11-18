# Spike de rendimiento (desechable)

Objetivo y criterios: `docs/brief.md` §5 y `docs/prd.md` (NFR-1..7). El código de aquí **no** se amplía:
se mide, se documenta en `docs/spike-resultados.md` y se descarta o queda como referencia.

## Estructura
| Carpeta | Qué | Dónde compila |
|---|---|---|
| `helper/` | `agm-helper`: binario Linux, posee PTYs nativas, protocolo binario por stdio de `wsl.exe` (ruta b) | WSL (`~/.cargo/bin/cargo`) |
| `gpui/` | F1: Rust + GPUI + alacritty_terminal | Windows (`cargo.exe`) |
| `tauri/` | F2: Tauri v2 + xterm.js WebGL (línea base) | Windows (`cargo.exe` + `pnpm`) |
| `bench/` | Scripts PowerShell de medición + `results/*.json` | Windows |
| `tmux/agm.conf` | tmux.conf apto para Claude (socket `-L agm`) | — |

## Compilar en Windows desde WSL
- `spike/sync-win.sh` copia `spike/` a `C:\Users\angel\dev\gm-spike` (sin `target/` ni `node_modules/`) y trae de vuelta `bench/results`.
- Toolchain Windows: `/mnt/c/Users/angel/.cargo/bin/cargo.exe` (rustc 1.100, MSVC, SDK 10.0.26100); `node.exe`, `pnpm` vía `cmd.exe /c` con `cd /d C:\...` (cmd no acepta cwd UNC: ejecutar desde `/mnt/c`).
- Las ventanas aparecen en el escritorio del usuario: cerrarlas siempre al terminar cada medición.

## Convenciones de medición (comunes a F1, F2 y Windows Terminal)
- Build `--release`. 10 repeticiones salvo indicación. Reportar p50/p95.
- Reloj: QPC (`std::time::Instant` en Windows usa QPC). Las apps aceptan `--bench <escenario>` y escriben
  `bench/results/<candidato>-<ruta>-<escenario>.json` = `{candidate, route, scenario, unit, samples:[...], p50, p95, notes}`
  y salen solas al terminar.
- Escenarios: `startup` (proceso creado → primer frame con contenido; el script mide además desde `CreateProcess`),
  `latency` (200 pulsaciones inyectadas en el manejador de teclado de la app, no por el SO: t0 tecla, t1 eco recibido de la PTY,
  t2 `Present`/frame que contiene el eco; en `bash` sin tmux, con tmux y dentro de `claude`),
  `throughput` (`cat` 100 MB y `seq 1 5000000`: tiempo total, frames, p99 tiempo de frame),
  `ram` (6 y 10 terminales, 60 s reposo; lo mide `bench/ram.ps1` sumando WS y Private WS del árbol de procesos, `vmmem` aparte),
  `idle` (5 min con 6 `claude` inactivos: CPU media).
- Ruta (a): ConPTY con par `conpty.dll`+`OpenConsole.exe` empaquetado (NuGet Microsoft.Windows.Console.ConPTY) +
  `wsl.exe -d Ubuntu --cd <ruta> -- tmux -L agm -f <agm.conf> new -A -s <p>-<n>`.
- Ruta (b): `wsl.exe -d Ubuntu -- agm-helper --stdio` lanzado con **pipes** (sin ConPTY); el helper abre PTYs Linux.
- Proyecto de prueba para el árbol: `/home/angel/PROYECTOS/gestor-multiproyecto/spike/fixtures/big` (~20 k ficheros generados, en .gitignore) o un repo real grande.
