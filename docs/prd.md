# PRD: Gestor multiproyecto para Claude Code

Fecha: 2026-11-18 · Autor: PM (BMAD) · Entradas: `PROMPT-INICIAL.md`, `docs/brief.md`. Stack: **pendiente del spike** (finalistas F1 Rust+GPUI+alacritty_terminal, F2 Tauri v2+xterm.js); este PRD es agnóstico salvo en los NFR.

## 1. Objetivo y usuario
**Usuario único**: el propio desarrollador (Windows 11 + WSL2 Ubuntu, 6–10 proyectos Odoo/web/agentes). **Objetivo**: sustituir "una ventana de VS Code por proyecto" por una sola app nativa con pestañas por proyecto, árbol + visor ligero, varios terminales con `claude` interactivo, persistencia total y un panel global de estado/permisos. No es un IDE. **Éxito**: cerrar las N ventanas de VS Code y ver de un vistazo qué proyecto espera atención, con menos RAM que hoy.

## 2. Requisitos funcionales
| ID | Hito | Requisito |
|---|---|---|
| FR-1 | Fase cero | Un script/comando crea o reanuda una sesión tmux por proyecto y terminal (`tmux -L agm new -A -s <proyecto>-<n>`, cwd = carpeta del proyecto), sobre socket propio. |
| FR-2 | Fase cero | `tmux.conf` mínimo para Claude: `allow-passthrough on`, `focus-events on`, `extended-keys on`, truecolor (`terminal-overrides`/`RGB`), historial ampliado, sin conflicto con tmux del usuario/`agf start`. |
| FR-3 | Fase cero | Convivencia: las sesiones de `agf start` no se tocan ni renombran; se listan por separado. |
| FR-4 | MVP | Pestañas por proyecto (carpeta Windows `C:\…` o WSL `/home/…`): abrir, cerrar, reordenar. |
| FR-5 | MVP | Árbol de archivos por pestaña que respeta `.gitignore` y se refresca solo ante cambios (inotify en WSL, notificaciones nativas en Windows). |
| FR-6 | MVP | Visor de código con resaltado de sintaxis y apertura rápida. |
| FR-7 | MVP | Varios terminales por proyecto en paneles/divisiones (dividir, cerrar, redimensionar, foco), con `claude` interactivo y bash. |
| FR-8 | MVP | Terminal compatible con el TUI de Claude (ver §4). |
| FR-9 | MVP | Guardar/restaurar: pestañas, paneles, tamaños, carpetas y archivo abierto; las sesiones tmux sobreviven al cierre de la ventana y se reconectan al abrir. |
| FR-10 | MVP | Si la sesión tmux murió (p. ej. reinicio de Windows), relanzar con `claude --continue`/`--resume` en el mismo cwd. |
| FR-11 | v1 | Ayudante Linux en WSL (JSON-RPC por stdio de `wsl.exe`): árbol, inotify, git, receptor de hooks HTTP y status line. |
| FR-12 | v1 | Panel global: tarjeta por proyecto con estado (trabajando, esperando permiso/respuesta, terminado, error), alimentado por hooks oficiales (UserPromptSubmit, PreToolUse, Notification, PermissionRequest, Stop, StopFailure, SessionEnd) y reconciliado con `claude agents --json`; sin raspar pantalla. |
| FR-13 | v1 | Bandeja de peticiones entrantes: ver y responder allow/deny a permisos pendientes desde el panel. |
| FR-14 | v1 | Coste/tokens/contexto por sesión (vía status line) cuando esté disponible; si no, "n/d". |
| FR-15 | v1 | Notificación de Windows cuando una sesión pasa a "espera"; clic lleva al panel/terminal. |
| FR-16 | v1 | Integración `agf`: mostrar fase y feature de `PROJECT-STATE.md` de cada proyecto. |
| FR-17 | v1 | Edición ligera y guardado de archivos (sin refactor, LSP ni depurador). |
| FR-18 | v2 | El ayudante posee PTYs Linux nativas (sin ConPTY) si el spike lo respalda (regla de decisión del brief §5). |
| FR-19 | v2 | Pulido de rendimiento hasta cumplir todos los NFR en "Pasa". |

## 3. Requisitos no funcionales de rendimiento
Referencia: este PC (S1), build release, 10 repeticiones, p50/p95; método completo en brief §5. "Pasa" = objetivo; entre paréntesis, límite "Marginal".
| ID | Métrica | Objetivo (Marginal) | Método de medición |
|---|---|---|---|
| NFR-1 | Arranque en frío | < 300 ms (≤ 500) | Script PowerShell con `Stopwatch` desde `CreateProcess` hasta primer frame; marca interna QPC + grabación ≥120 fps; frío = tras reinicio y caché evictada; se informa también templado. |
| NFR-2 | Latencia interna de app | < 10 ms (≤ 16) | Marca QPC en evento de tecla, eco de PTY y `Present`; descompone app/PTY/ConPTY. |
| NFR-3 | Latencia del recorrido completo p50 (tecla → PTY → eco WSL → `Present`) | ≤ 30 ms (≤ 50 marginal) | Medición interna con QPC en la propia app (200 pulsaciones), en `bash` sin tmux, con tmux y dentro de `claude`, para cada ruta PTY. Sin Typometer. Validación externa opcional (vídeo a cámara lenta con el móvil, ~20 muestras, también en Windows Terminal) solo si dos candidatos quedan a < 5 ms. |
| NFR-4 | RAM con 10 terminales | < 150 MB (≤ 250) | Working Set y Private WS sumados del árbol de procesos de la app (incl. `msedgewebview2` si aplica) tras 60 s en reposo; `vmmem`/WSL aparte. |
| NFR-5 | Scroll de salida masiva | ≥ 60 fps y p99 de frame < 16,7 ms (≥ 30) | `cat` de 100 MB y `seq 1 5000000`; PresentMon/contador interno; MB/s frente a Windows Terminal; sin artefactos. |
| NFR-6 | CPU en reposo | < 1 % (≤ 3) | 5 min con 6 sesiones `claude` inactivas; CPU media del árbol, wakeups y GPU. |
| NFR-7 | Restauración | < 2 s hasta terminales reconectados con 10 paneles | Cronómetro interno desde arranque hasta último panel con prompt visible. |

## 4. Compatibilidad del terminal con el TUI de Claude (checklist verificable)
- [ ] Color verdadero (24 bit) · [ ] Pantalla alternativa (entrar/salir sin restos) · [ ] Ratón SGR (clic, rueda, arrastre).
- [ ] Pegado entre corchetes (DEC 2004) · [ ] Eventos de foco (DEC 1004), también a través de tmux.
- [ ] Shift+Enter emite `\x1b\r` · [ ] Backspace emite DEL (0x7f).
- [ ] Sincronización DEC 2026 (sin parpadeo en redibujados) · [ ] Teclado extendido/Kitty si ConPTY lo permite (si no, degradación documentada).
- [ ] Redimensionado sin duplicar pantalla ni corromper scrollback · [ ] UTF-8 sin cortes en límites de lectura, emoji/ancho doble correctos.
- [ ] Scroll del historial y selección/copiar sin romper el modo ratón · [ ] Cierre de panel/ventana sin cuelgues de ConPTY.
- [ ] Funciona igual con y sin tmux intermedio (`allow-passthrough on`).

## 5. Criterios de aceptación por hito
| Hito | Criterio medible |
|---|---|
| Fase cero | Given tmux 3.4 en WSL, When ejecuto el comando para un proyecto dos veces, Then hay una sola sesión `agm` y la segunda ejecución se reengancha. `claude` dentro pasa el checklist §4 en un terminal externo (Windows Terminal). Las sesiones `agf` siguen intactas. |
| MVP | Given 3 proyectos (2 WSL, 1 Windows) con 2–3 paneles cada uno, When cierro la ventana y la reabro, Then pestañas, paneles, tamaños y cwd son idénticos y las sesiones `claude` siguen vivas (mismo PID). Given reinicio de WSL, Then se relanza `claude --continue`. Árbol respeta `.gitignore` (repo ~20 k ficheros) y refleja crear/borrar en < 1 s. Checklist §4 completo. NFR-1…NFR-6 sin "Falla". |
| v1 | Given una sesión que pide permiso, When llega el hook PermissionRequest, Then el panel muestra "esperando" en < 1 s, notifica, y allow/deny desde el panel se aplica en la sesión. Fase/feature de `agf` visibles para todo proyecto con `PROJECT-STATE.md`. Con un campo desconocido en un hook, la app no falla. Editar y guardar un archivo conserva codificación y finales de línea. |
| v2 | Todos los NFR en "Pasa"; si FR-18 entra, latencia p50 ≥ 30 % o ≥ 10 ms menor que con ConPTY. |

## 6. Restricciones
- **Facturación**: cada panel ejecuta el `claude` interactivo oficial; la app solo observa. Prohibido `claude -p` y el Agent SDK para simular el chat.
- **Adaptador de Claude aislado** en un único módulo; tolerante a campos desconocidos y a ausencia de hooks/`agents --json` (degrada a "desconocido"); versión probada registrada (hoy 2.1.327).
- **Arquitectura** (validar): núcleo sin UI separado de la capa gráfica; tmux con socket propio.
- **Fuera de alcance**: depurador, LSP completo, extensiones/plugins, sincronización en la nube, macOS/Linux como escritorio, distribución pública firmada.

## 7. Supuestos
- P1: usuario único, PC S1; distribución solo personal (sin firma, SmartScreen aceptable).
- P2: stack pendiente del spike (F1 vs F2, tope 10 días); los NFR son la puerta de decisión.
- P3: latencia partida en interna <10 ms / externa ≤30 ms (brief), por no aislar ConPTY el dato de Chad Austin.
- P4: Fase cero es independiente de la app y de FR-18; tmux es el mecanismo de persistencia del MVP.
- P5: coste/tokens (FR-14) depende de la status line; es "mejor esfuerzo".
- P6: carpetas de Windows se abren con shell Windows (o WSL vía `/mnt/c`); los hooks se configuran a nivel de usuario (`~/.claude/settings.json`), así que el panel observa y puede responder permisos de cualquier sesión `claude` en WSL (incluidas las tmux de `agf`), asignándolas a proyecto por `cwd`; las sesiones sin pestaña abierta aparecen como "externas" en el panel.
- P7: la edición (FR-17) llega en v1; el MVP es visor.

## 8. Riesgos principales
| # | Riesgo | Mitigación |
|---|---|---|
| R1 | API inestable de GPUI (`gpui-pre`) | Núcleo sin UI; plan B WPF/iced; control de entrega Tauri. |
| R2 | ConPTY: cuelgues al cerrar, UTF-8 partido, DLL desincronizada, suelo de latencia | Empaquetar `conpty.dll`+OpenConsole; ruta (b) por ayudante; medición descompuesta. |
| R3 | Cambios en Claude Code (hooks, `agents --json`, `--bg`) | Adaptador aislado, tolerante, versión fijada y test de contrato. |
| R4 | NFR de RAM/arranque no cumplibles con Tauri y GPUI inmaduro | Spike con reglas de decisión; preguntar al usuario antes de aceptar no nativo. |
| R5 | Deriva a IDE | Alcance §6; edición ligera. |
| R6 | Licencias (Zed terminal GPL; Runner cambió a MIT) | Verificar antes de reutilizar código. |
