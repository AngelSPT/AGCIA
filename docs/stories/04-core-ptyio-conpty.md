# 04 — Núcleo: PtyIo, ConPty y emulación (headless)
**Objetivo:** `agm-core` abre una ConPTY con `wsl.exe … tmux new -A` y parsea la salida en `alacritty_terminal`, probado sin UI.
**Cubre:** FR-8 (base), FR-1 (uso), NFR-2/NFR-3 (instrumentación QPC).
**Dependencias:** 01 (y 02 para el comando tmux).
**Alcance — incluye:** trait `PtyIo {write, resize, read-callback, close, exit}`; `ConPty` con `conpty.dll`+`OpenConsole.exe` empaquetados (no versionados, S12; script de descarga); hilo lector que parsea bajo lock; UTF-8 sin cortes en límites de lectura; `Command`/`Event` tipados; cierre sin cuelgue; modo `--bench remote`. **No incluye:** UI, renderizado, persistencia.
**Criterios de aceptación**
- Given `ConPty` lanzando `bash` en tmux, When envío `echo ñ😀` y leo la rejilla, Then aparece el texto sin cortes UTF-8.
- Given una PTY abierta, When llamo `close()` 50 veces en bucle, Then el proceso termina sin cuelgues (timeout 5 s).
- Given `claude` abierto, When `--bench remote` con `less`, Then `ALT_SCREEN` entra y sale sin restos (`bench/altscreen.ps1`).
**Cómo verificar:** `cargo.exe test -p agm-core` (tests de integración con `wsl.exe`); `bench/altscreen.ps1`.
**Notas de arquitectura:** architecture §2 (Terminales), §3, §4 (core↔UI); riesgo R2 del PRD.
