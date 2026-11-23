# PRD: AGCIA (gestor multiproyecto para Claude Code)

Fecha: 2026-11-18 · v1: 2026-11-20 · Autor: PM (BMAD) · Entradas: `PROMPT-INICIAL.md`, `docs/brief.md`, `docs/mvp-resultados.md`, `brand/README.md`. Stack decidido (S13): Rust + GPUI + `alacritty_terminal`, núcleo sin UI. **MVP completado (2026-11-20)**: FR-1…FR-10 y story 17 (marca) entregados; sus filas/criterios se conservan abajo como histórico. Producto: **AGCIA**; el nombre interno (crates, binario, socket) sigue siendo `agm`.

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
| FR-11 | v1 | Ayudante Linux en WSL: receptor de hooks (socket Unix + `agm-helper hook`), git y status line, sobre el protocolo ya existente (árbol/inotify entregados en MVP). |
| FR-12 | v1 | Panel global: tarjeta por proyecto con estado (trabajando, esperando permiso/respuesta, terminado, error), alimentado por hooks oficiales (UserPromptSubmit, PreToolUse, Notification, PermissionRequest, Stop, StopFailure, SessionEnd) y reconciliado con `claude agents --json`; sin raspar pantalla. |
| FR-13 | v1 | Bandeja de peticiones entrantes: ver y responder allow/deny a permisos pendientes desde el panel (condicionado al spike A2; si no, solo notificación). |
| FR-14 | v2 | Coste/tokens/contexto por sesión (status line), mejor esfuerzo; si no, "n/d". Movido a v2 por el usuario (S32). |
| FR-15 | v1 | Notificación de Windows cuando una sesión pasa a "espera"; clic lleva al panel/terminal. |
| FR-16 | v1 | Integración `agf`: fase y feature de `PROJECT-STATE.md` por proyecto. |
| FR-17 | v1 | Edición ligera y guardado de archivos (sin refactor, LSP ni depurador). |
| FR-18 | v2 | El ayudante posee PTYs Linux nativas (sin ConPTY) si lo respalda el brief §5. |
| FR-19 | v1 | Pulido de rendimiento y robustez: parche vsync de GPUI (margen a NFR-2/3), CPU del árbol Windows en ráfagas sobre carpetas ignoradas (filtrar antes de vigilar), fuente de respaldo Nerd Font/Powerline (S23), arranque en frío real y NFR-5 sin paradas. |
| FR-20 | MVP (entregado) | Marca AGCIA en la app: icono del `.exe`/ventana y nombre visible (story 17). |
| **FR-21** | v1 | **Sistema visual y tema** (núcleo del rediseño). Un único módulo de tema con tokens (color, tipografía, espaciado, radios, bordes, elevación, movimiento) derivados de la marca: negro `#111111` y blanco como base, beige arcilla `#D9A07A` solo como acento (foco, selección, estado activo), grises neutros derivados; Space Grotesk (UI) y JetBrains Mono (código/etiquetas) embebidas (OFL). Tema oscuro por defecto; el claro se define con los mismos tokens. Ningún componente usa valores literales. Principio rector: **elegancia** = pocos elementos, jerarquía clara, espaciado generoso, bordes finos, sin ruido ni adornos. Referencia de ideas: Claude Desktop (no se copia). |
| **FR-22** | v1 | Rediseño del marco con el sistema visual: barra de pestañas, divisiones y foco de paneles, barra de estado, diálogos/menús, estados vacíos (sin proyectos, sin sesión, helper no instalado) con mensaje y acción clara, y microinteracciones sobrias (hover, foco, transición ≤ 150 ms). |
| **FR-23** | v1 | Rediseño de árbol de archivos, visor y paleta Ctrl+P (iconografía por tipo, sangría, selección, tema de resaltado `syntect` coherente con la paleta de marca). |
| **FR-24** | v1 | Diseño del panel global (FR-12/13/15) y de la bandeja: tarjetas, indicadores de estado y notificaciones construidos desde el primer día con FR-21 (los colores de estado son semánticos y accesibles, no solo el beige). |
| **FR-25** | v1 | Deuda UX: (a) selección arrastrada que acaba fuera del terminal deja tmux en modo copia; (b) cerrar una pestaña mata las sesiones tmux de todos sus paneles; (c) teclado y acentos del visor y la paleta (Ctrl+P pisa readline, `INPUT_BLOCKED` atado al ciclo de vida del modal, fuzzy sin normalizar acentos, teclas muertas sin fuga a tmux). |
| **FR-26** | v1 | **Barra de título personalizada (S54).** Ventana sin decoraciones nativas con barra propia de ~32 px (`bg.base`, borde inferior `subtle`): marca «<A>» en texto (S47), nombre del proyecto activo y botones propios minimizar, maximizar/restaurar y cerrar. Conserva el comportamiento de ventana de Windows 11: arrastre, doble clic, Aero Snap y Snap Layouts, menú del sistema, bordes de redimensionado y maximizado dentro del área de trabajo. Las pestañas siguen debajo (no se integran en la barra, decisión del usuario). **Sustituye** la «barra de título nativa oscura» de S43 y la decisión 2 de `docs/ux-direccion-visual.md`; el resto de S43 sigue vigente. Story 38. |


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
| NFR-8 | Contraste (v1) | Texto normal ≥ 4,5:1 y componentes/foco ≥ 3:1 (WCAG AA) en todos los pares token fondo/primer plano, en el tema oscuro (único en v1, S32) | Test automático que recorre los pares declarados del módulo de tema (beige sobre blanco nunca para texto: ≈ 2,3:1). |
| NFR-9 | Coherencia de tokens (v1) | 0 colores, tamaños de fuente ni espaciados literales fuera del módulo de tema | Test/grep en CI sobre `agm-ui` y `agm-app`; revisión visual QA con capturas de cada pantalla (pestañas, paneles, árbol, visor, paleta, panel global, estados vacíos). |
| NFR-10 | Coste del rediseño (v1) | NFR-1 y NFR-6 siguen en "Pasa" con fuentes embebidas y animaciones; NFR-4 sin subir > 10 MB | Se repiten `startup.ps1`, `idle.ps1` (6 `claude`, 5 min, n=3) y `ram.ps1` antes y después; animaciones solo bajo demanda (sin temporizadores en reposo), ≤ 150 ms y desactivadas si Windows pide reducir movimiento. |

Nota (cierre MVP): la referencia de NFR-4 es Private WS (el Working Set suma ~712 MB por páginas compartidas).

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
| v1 | (1) Spike A2 documentado con veredicto (decisión por stdout sí/no) antes de FR-13. (2) Given una sesión que pide permiso, When llega el hook `PermissionRequest`, Then el panel muestra "esperando" en < 1 s, notifica con clic que lleva al terminal y, si A2 es sí, allow/deny desde el panel se aplica en la sesión. Un campo desconocido en un hook no hace fallar la app. (3) Fase/feature de `agf` visibles en todo proyecto con `PROJECT-STATE.md`. (4) Editar y guardar conserva codificación y finales de línea. (5) Deuda UX FR-25: tras un arrastre que acaba fuera no queda modo copia (4/4); cerrar una pestaña no deja sesiones tmux huérfanas; teclas muertas y acentos funcionan en visor y paleta. (6) Visual: NFR-8, NFR-9 y NFR-10 en "Pasa"; capturas de todas las pantallas revisadas por QA y por el usuario con el criterio "limpio, elegante, software/IA/desarrollo"; todas las pantallas nuevas (panel, bandeja, vacíos) usan FR-21 desde su story. (7) FR-19: CPU del árbol Windows < 5 % de un núcleo en ráfaga sobre carpetas ignoradas; prompt con Nerd Font sin cajas; NFR-2 app p50 < 10 ms con holgura (≥ 1 ms). |
| v2 | Todos los NFR en "Pasa"; si FR-18 entra, latencia p50 ≥ 30 % o ≥ 10 ms menor que con ConPTY. |

## 6. Restricciones
- **Facturación**: cada panel ejecuta el `claude` interactivo oficial; la app solo observa. Prohibido `claude -p` y el Agent SDK para simular el chat.
- **Adaptador de Claude aislado** en un único módulo; tolerante a campos desconocidos y a ausencia de hooks/`agents --json` (degrada a "desconocido"); versión probada registrada (hoy 2.1.327).
- **Arquitectura** (validar): núcleo sin UI separado de la capa gráfica; tmux con socket propio.
- **Fuera de alcance**: depurador, LSP completo, extensiones/plugins, sincronización en la nube, macOS/Linux como escritorio, distribución pública firmada; en v1 además: editor de temas por el usuario, tema que sigue al sistema, animaciones decorativas, copiar la UI de Claude Desktop.

## 6b. Orden e hitos de v1 (S25, usuario)
| Hito | Contenido | Notas |
|---|---|---|
| v1-01 | Spike A2 (permisos por stdout) ∥ FR-25 deuda UX | Sin dependencias entre sí; máximo 2 ciclos simultáneos. |
| v1-02 | FR-21 sistema visual (tokens, tema, fuentes) y aplicación al marco (FR-22) | Antes de crear UI nueva. |
| v1-03 | FR-23 retoque de árbol/visor/paleta ∥ FR-11 (receptor de hooks, git, status line) | UI existente y backend sin UI en paralelo. |
| v1-04…06 | **Puerta estética previa:** el usuario aprueba capturas/maqueta del panel global (S32); después FR-12 + FR-24 → FR-13 → FR-15 (en bloque) | Panel, bandeja y notificaciones ya con el sistema visual. |
| v1-07 | FR-16 | FR-14 pasa a v2 (S32). |
| v1-08 | FR-17 edición ligera | |
| v1-08b | FR-26 barra de título personalizada (S54, story 38) | Tras la story 30 y antes del cierre; toca la ventana (`agm-ui`) y el marco de la 23, no la bandeja. |
| v1-09 | FR-19 pulido (vsync, CPU árbol, Nerd Font, frío real) y cierre de NFR-8…10 | |

## 7. Supuestos
- P1: usuario único, PC S1; distribución solo personal (sin firma, SmartScreen aceptable).
- P2: stack pendiente del spike (F1 vs F2, tope 10 días); los NFR son la puerta de decisión.
- P3: latencia partida en interna <10 ms / externa ≤30 ms (brief), por no aislar ConPTY el dato de Chad Austin.
- P4: Fase cero es independiente de la app y de FR-18; tmux es el mecanismo de persistencia del MVP.
- P5: coste/tokens (FR-14) depende de la status line; es "mejor esfuerzo".
- P6: carpetas de Windows se abren con shell Windows (o WSL vía `/mnt/c`); los hooks se configuran a nivel de usuario (`~/.claude/settings.json`), así que el panel observa y puede responder permisos de cualquier sesión `claude` en WSL (incluidas las tmux de `agf`), asignándolas a proyecto por `cwd`; las sesiones sin pestaña abierta aparecen como "externas" en el panel.
- P7: la edición (FR-17) llega en v1; el MVP es visor.

- S26 (PM): el rediseño visual (FR-21…24) se planifica como requisito central de v1; la elegancia es el criterio de aceptación estético y se comprueba con NFR-8/9/10 más revisión de capturas por el usuario (lo subjetivo no se automatiza).
- S27 (PM): el sistema visual (FR-21) va en v1-02, antes de FR-12/13/15, porque esas stories crean UI nueva y reconstruirla después duplicaría trabajo; el retoque de pantallas existentes (FR-22/23) va después de tener tokens, no junto a la deuda UX, que no necesita el tema y se mantiene en v1-01 con el spike (orden S25 respetado). Alternativa descartada: rediseñar todo al final (rehacer FR-12/13/15).
- S28 (PM): tema oscuro es el principal (afinidad con terminal y marca); el claro se define con los mismos tokens pero su pulido no bloquea v1. Beige arcilla solo acento y nunca texto pequeño sobre blanco (brand/README). Estados (error, aviso, ok) usan colores semánticos auxiliares derivados, no ampliando la paleta de marca en logo ni icono.
- S29 (PM): fuentes Space Grotesk y JetBrains Mono embebidas en el binario (SIL OFL, avisos de licencia incluidos). El terminal puede seguir con Cascadia Mono o pasar a JetBrains Mono según NFR-2/3 y el cierre de Nerd Font; se decide en v1-02 midiendo, sin degradar latencia.
- S30 (PM): el nombre visible es AGCIA; `agm` se mantiene en crates, binario, socket tmux (`-L agm`) y protocolo.
- S31 (PM): FR-19 (antes v2) pasa a v1 por S23 y S25; FR-18 sigue en v2. Las observaciones de QA no listadas en FR-19/FR-25 quedan en el backlog de `docs/stories/README.md`.
- S32 (usuario, 2026-11-20): (a) fuente del terminal = Nerd Font (propuesta: JetBrainsMono Nerd Font, OFL, embebida; unifica con la marca y resuelve los glifos Nerd/Powerline, que sale de FR-19); (b) sin tema claro en v1 (futuro, no prioritario); S28 queda en solo tema oscuro; (c) puerta estética: el usuario aprueba capturas/maqueta del panel global antes de implementar FR-12/FR-24; (d) FR-14 (coste/tokens) pasa a v2.
- S54 (usuario, 2026-11-23): la barra de título será PERSONALIZADA al estilo AGCIA y sustituye a la «barra de título nativa oscura» de S43 (solo esa parte; el resto de S43 sigue). Barra fina propia de ~32 px con «<A>», nombre del proyecto activo y botones propios minimizar/maximizar/cerrar; pestañas debajo; integrar las pestañas en la barra queda descartado. Supuestos del PM (FR-26, story 38): (a) el nombre mostrado es el del proyecto de la pestaña activa y «AGCIA» si la activa es «Panel»; (b) el botón cerrar usa el estilo de la marca (hover/pulsado con `status.error` sobre su tinte, sin rojo de sistema `#C42B1C`) para no ampliar la paleta; (c) se exige Snap Layouts al pasar sobre maximizar (Windows 11) y, si GPUI no lo permite sin rutas inestables, se acepta Aero Snap por arrastre/teclado y se documenta; (d) el «cero mantenimiento» de la barra nativa se asume a cambio (riesgo R13); (e) la maqueta `Workspace.dc.html` (barra «nativa») se actualiza como tarea de la story; (f) sin cambios de estado persistido.
- Resueltos por el MVP: A1 (helper con ListTree/Watch), A6 (`syntect`); A2 sigue abierto hasta el spike (S16).

## 8. Riesgos principales
| # | Riesgo | Mitigación |
|---|---|---|
| R1 | API inestable de GPUI (`gpui-pre`) | Núcleo sin UI; plan B WPF/iced; control de entrega Tauri. |
| R2 | ConPTY: cuelgues al cerrar, UTF-8 partido, DLL desincronizada, suelo de latencia | Empaquetar `conpty.dll`+OpenConsole; ruta (b) por ayudante; medición descompuesta. |
| R3 | Cambios en Claude Code (hooks, `agents --json`, `--bg`) | Adaptador aislado, tolerante, versión fijada y test de contrato. |
| R4 | NFR de RAM/arranque no cumplibles con Tauri y GPUI inmaduro | Spike con reglas de decisión; preguntar al usuario antes de aceptar no nativo. |
| R5 | Deriva a IDE | Alcance §6; edición ligera. |
| R6 | Licencias (Zed terminal GPL; Runner cambió a MIT) | Verificar antes de reutilizar código. |
| R13 | Barra de título propia en GPUI (S54): regresiones de arrastre, Snap, maximizado, DPI o menú del sistema que la nativa daba gratis | Story 38 con checklist de comportamiento en Windows y plan de reversa a la barra nativa oscura (un único punto de configuración de la ventana). |
