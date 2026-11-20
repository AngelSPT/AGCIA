# Arquitectura: Gestor multiproyecto para Claude Code

Fecha: 2026-11-19 · Autor: Architect (BMAD) · Entradas: `docs/prd.md`, `docs/spike-decision.md` (cerrada), `spike/helper/PROTOCOL.md`, `spike/tmux/agm.conf`. El código del spike es referencia, no base.

## 1. Contexto y stack
App de escritorio Windows 11 de usuario único; los terminales ejecutan `claude` interactivo en WSL2. **Rust + GPUI (`gpui-pre =0.3.12`, fijado con `=`) + `alacritty_terminal =0.26.0`**; núcleo sin UI. Plan B: Tauri (control validado: teclas muertas OK, falla NFR-1 con 838 ms).

Workspace Cargo (raíz del repo, `crates/`):
| Crate | Destino | Contenido |
|---|---|---|
| `agm-core` | Windows, **sin dependencias de UI** | Modelo (proyectos, pestañas, paneles), estado/config, trait `PtyIo`, emulación (`alacritty_terminal`), cliente del helper, adaptador de Claude (hooks, status line, `agents --json`), mapeo evento→proyecto por cwd. Comunica con la UI solo por `Event` (canal) y `Command` (llamadas). |
| `agm-ui` | Windows, GPUI | Ventana, pestañas, paneles, `TermView`, árbol, visor, panel global, `EntityInputHandler`. Único crate que importa `gpui`. |
| `agm-proto` | ambos | Tramas y tipos del protocolo app↔helper (compartido, sin I/O). |
| `agm-helper` | Linux (WSL), `~/.local/bin` | Árbol (`ignore`), inotify (`notify`), receptor de hooks, PTYs propias (solo v2). Binario `agm-helper --stdio` y subcomando `agm-helper hook`. |
| `agm-app` | Windows | `main`: arranque, une core y ui. |

Licencia de GPUI (verificada 2026-11-19 en el registro cargo): los 14 crates `gpui-pre*` 0.3.12 declaran `license = "Apache-2.0"` y traen `LICENSE-APACHE` (sin GPL). Regla: **no copiar código de Zed con licencia GPL** (p. ej. el terminal de Zed); versión fijada; revisar la licencia de cualquier crate de terceros antes de reutilizarlo. Madurez: espejo de GPUI de Zed, API inestable: se absorbe con el núcleo sin UI y el plan B Tauri.

## 2. Componentes
- **Terminales (MVP, ruta a):** `conpty.dll` + `OpenConsole.exe` empaquetados (no versionados, S12) + `wsl.exe -d Ubuntu --cd <ruta> -- tmux -L agm -f agm.conf new -A -s <proyecto>-<n>`. Trait `PtyIo { write, resize, read-callback, close, exit }` con implementaciones `ConPty` (MVP) y `HelperPty` (v2, FR-18: tramas Open/Input/Output/Resize/Close del protocolo). Elegir la ruta es una opción de config por panel; adelantar (b) solo si NFR-1 no baja de 500 ms con la mitigación de §5.
- **Persistencia:** Fase cero = `agm.conf` + script de arranque con `new -A` (socket `-L agm`, no toca `agf`). La app guarda el layout; al abrir reengancha con `new -A`; si la sesión murió, ejecuta `claude --continue` en el cwd (FR-10).
- **Helper (árbol): se adelanta al MVP.** FR-5 (MVP) exige árbol con `.gitignore` y refresco <1 s en WSL, y por UNC cuesta ~4 s contra 19 ms del helper. Por tanto **`ListTree`/`Watch` del helper entran en el MVP** (un único `agm-helper` por distro, instalado por script). Hooks, git y status line del helper siguen en v1 (FR-11). Carpetas Windows (`C:\`) usan `ignore` + `notify` en proceso.
  - `Watch` mejorado: suscribir solo los directorios que devuelve `ignore` (no los ignorados) para no agotar `max_user_watches`.
- **Hooks globales y permisos (v1, S8):** `~/.claude/settings.json` registra el comando `agm-hook` (= `agm-helper hook <evento>`) para UserPromptSubmit, PreToolUse, Notification, PermissionRequest, Stop, StopFailure, SessionEnd. El comando lee el JSON del stdin y lo envía por un **socket Unix** (`$XDG_RUNTIME_DIR/agm/hook.sock`) al helper, que lo reenvía a la app como trama `HookEvent`. Se asocia a proyecto por `cwd` (prefijo más largo; sin coincidencia = sesión "externa"). Si el socket no existe (app cerrada) el comando sale 0 al instante sin salida (Claude sigue con su flujo normal). Para `PermissionRequest` el comando **espera** la decisión (timeout configurable, 55 s por defecto) y la imprime en el JSON de salida del hook; al expirar, sale sin decisión y Claude muestra su prompt. Ningún campo desconocido provoca fallo (serde con `#[serde(default)]`, `flatten`).
- **Status line y coste (v1, mejor esfuerzo):** `statusLine.command` = `agm-helper statusline`, que lee el JSON de Claude, lo reenvía como `StatusEvent` y imprime una línea mínima. Si el usuario ya tiene status line, se encadena la suya. Sin datos = "n/d".
- **Estado y config:** `%APPDATA%\agm\config.toml` (opciones, rutas) y `%APPDATA%\agm\state.json` (layout de pestañas, paneles, tamaños, archivo abierto; escritura atómica con `.tmp`+rename, versión de esquema). Logs en `%LOCALAPPDATA%\agm\logs`. Lado WSL: `~/.local/bin/agm-helper`, `~/.config/agm/agm.conf`.
- **Recuperación (story 11, `agm_core::recover`):** un panel restaurado de `state.json` cuya sesión no figura en `tmux list-sessions` (una sola consulta compartida) se recrea con el mismo `new -A -s <sesión>` y cwd, y su comando inicial pasa a `claude --continue`; si falla en <15 s (sin conversación) cae a `claude` limpio (no `--resume`: abre un selector interactivo). Paneles nuevos y `bash` no se tocan. Aviso: línea tenue `[agm] ...` en el propio panel. La línea solo lleva texto fijo + el `cmd` del usuario: ninguna ruta/nombre entra en ella.

## 3. Flujos clave
```
Arranque/restauración: main → ventana + primer frame (sin PTY) → leer state.json
  → por panel (asíncrono, tras 1er frame): crear ConPTY → tmux new -A → pintar al llegar el prompt
Tecla:  Window input (EntityInputHandler) → agm-core Command::Input → PtyIo.write → ConPTY/tmux
        PTY → hilo lector (parsea bajo lock en alacritty_terminal) → poke → cx.notify → paint (filas sucias)
Permiso: claude → hook agm-hook → hook.sock → helper → HookEvent (stdio) → core (cwd→proyecto)
        → Event::Permission → panel (tarjeta + notificación) → usuario allow/deny
        → Command::Decide → helper → hook.sock → agm-hook imprime decisión → claude
```

**Restauración (story 10).** Al reabrir arrancan TODAS las pestañas (la activa primero), no solo la visible: así un
layout de 10 paneles cumple NFR-7 sin recorrer pestañas. Coste medido por QA (`bench/ram.ps1`): unos **9,8 MB por panel**
(Private WS, incluye ConPTY + `wsl.exe` + tmux client), de modo que con **16 paneles o más** repartidos en varias
pestañas se supera el límite de 150 MB de NFR-4 (10 paneles: 105 MB; 15: 147 MB). Decisión aceptada para el MVP; la
mitigación (arranque diferido por pestaña inactiva) queda para la story 11. Topes del layout (defensa contra
`state.json` hostil y contra la pila de la UI): **32 paneles y 16 niveles de división** por pestaña
(`agm_core::layout::{MAX_PANES, MAX_DEPTH}`, aplicados al importar y al dividir); ratios acotados a [0,05; 0,95]; un
layout ilegible o incoherente deja esa pestaña con 1 panel y un aviso sin descartar el resto del estado. La ventana se
guarda en píxeles físicos y se reabre en el monitor que contiene su barra de título, convertida con la escala de ESE
monitor (`agm_core::winplace`); si ya no existe, se centra en el principal.

## 4. Protocolos e interfaces
- **App↔helper:** `spike/helper/PROTOCOL.md` es la base y se declara **protocolo v1**: trama `u8 tipo | u32 LE id | u32 LE len | payload`. Añadidos de v1: `0x08 Hello` (C→H, JSON `{proto:1, app}`) y `0x87 HelloOk` (H→C, `{proto:1, helper_version}`); versión distinta = la app avisa e ignora el helper. Para hooks: `0x88 HookEvent` (H→C, JSON) y `0x09 HookDecision` (C→H, JSON `{id, decision}`); `0x8A StatusEvent`; `0x8F Error` (H→C, JSON con mensaje; p. ej. ruta inexistente en `ListTree`/`Watch`, añadido en story 12). Story 14 (visor, aditivo, sin subir `proto`): `0x0A ReadFile` (C→H, JSON `{path, max}`) y `0x89 FileData` (H→C, `u8 flags (bit0=truncado) | u64 LE tamaño total | bytes`); el helper acota `max` a `MAX_PAYLOAD-16`, solo lee ficheros regulares (`stat` previo, `open` con `O_NONBLOCK`, `fstat` del fd: un FIFO/dispositivo responde `Error` al instante, nunca cuelga) y responde `Error` ante JSON inválido. El `HelloOk` añade `features: ["read_file", ...]` (campo opcional; ausente = helper antiguo) para que la app avise al instante. **Reglas de numeración:** C→H `< 0x80`, H→C `>= 0x80`; añadir tipos es aditivo (no sube `proto`) pero SOLO con tipos libres: ocupados 0x05–0x0A y 0x84–0x89, 0x8F; reservados a hooks/estado 0x09, 0x88, 0x8A (un test de `agm-proto` falla si una constante duplica o reutiliza un reservado). **Decisión (story 14):** el visor sigue symlinks y lee rutas absolutas fuera del raíz del proyecto (visor local de solo lectura, el estado lo escribe el propio usuario; no es frontera de seguridad). Si algún día abre rutas de fuentes no confiables (enlaces del terminal, hooks) hay que acotarlo al raíz. Cambios incompatibles suben `proto`; los tipos desconocidos se descartan. El `agm-proto` crate es la única fuente de las tramas.
- **core↔UI:** `Command` (UI→core) y `Event` (core→UI) por canales tipados; el core nunca llama a GPUI. Así los tests del core no abren ventana.

## 5. Decisiones de riesgo (criterios verificables para las stories)
| Riesgo | Decisión | Criterio de aceptación |
|---|---|---|
| Entrada de texto | `EntityInputHandler` obligatorio desde la primera story de terminal; `on_key_down` solo para teclas especiales/atajos | Teclas muertas ES y LatAm (`´a`, `´e`, `~n`, `^a`, `¨u`), AltGr (`~ @ { }`) y un IME básico llegan a la PTY sin dobles entradas ni pérdidas; prueba con `ime-test.ps1` + comprobación manual en `claude`. |
| NFR-1 arranque (marginal 320–448 ms) | Pintar el primer frame antes de crear ConPTY; sesiones asíncronas después | Primer frame < 300 ms p50 (n ≥ 10) con las marcas de `startup.ps1`. |
| NFR-6 CPU reposo GPUI | Aceptado en MVP (0,75–0,90 %). Story técnica v1: vendorizar/parchear el `VSyncProvider` de `gpui-pre-windows` para no invalidar sin frame pedido | `idle.ps1`, n ≥ 3, media < 1 % (regresión). |
| Licencia/madurez GPUI | Ver §1: Apache-2.0; no copiar GPL; versión fija; plan B Tauri | `cargo deny`/revisión de licencias sin GPL en el árbol de dependencias de `agm-app`. |

- **Seguridad de procesos (story 08, QA rondas 2–4):** toda invocación de `wsl.exe` se construye en `agm-core/src/wsl.rs` (`--exec`, escapado MSVC; nunca `--cd` ni rutas/nombres dentro de una línea de shell; la carpeta va como argumento posicional del script fijo `CD_SCRIPT`). Nombres de sesión validados con `model::valid_session` (`^[A-Za-z0-9_-]+$`) y `#`→`##` en `tmux new -s`. Rutas con `$`/`|`/control se guardan en `@agm_cwd` como `hex:`. Toda story nueva que lance procesos o pase datos a tmux debe reutilizar estas funciones y añadir casos a `tests/wsl_hostile.rs`.

## 6. NFR y medición (harness = `spike/bench/`, se promueve a `bench/` sin cambios de método)
| NFR | Cómo se mide |
|---|---|
| 1 Arranque | `startup.ps1` (frío 1 + 10 templados) |
| 2/3 Latencia | `--bench latency` (QPC interno; bash, tmux, `claude`) |
| 4 RAM | `ram.ps1` (Private WS del árbol, 60 s) |
| 5 Scroll masivo | `--bench throughput` (`cat` 100 MB, `seq 1 5000000`) |
| 6 CPU reposo | `idle.ps1` (5 min, 6 `claude`), `idle-breakdown.ps1` para diagnóstico |
| 7 Restauración | `--bench remote`/cronómetro interno con 10 paneles |
Cada story que toque rendimiento adjunta el JSON de `bench/results`.

## 7. Decisiones abiertas y supuestos (para el PM)
- **A1:** el helper (solo árbol+watch) pasa al MVP; si el PM prefiere MVP mínimo, el árbol Windows/UNC no cumple FR-5 en WSL. Troceo: story "helper ListTree/Watch + instalador" antes de la del árbol.
- **A2:** `PermissionRequest` con respuesta desde el panel depende de que Claude 2.1.327 acepte decisión por stdout del hook; story de verificación temprana (spike pequeño) antes de FR-13. Si no, degradar a notificación.
- **A3:** orden de stories sugerido: workspace+CI de build → ventana+primer frame → terminal (con `EntityInputHandler`) → pestañas/paneles → persistencia → helper+árbol → visor → v1.
- **A4 (supuesto):** un helper por distro y por sesión de app; sin demonio persistente. Hooks con la app cerrada no hacen nada.
- **A5 (supuesto):** instalación del helper por script manual (`cargo build` en WSL + copia); sin firma ni actualización automática (S5).
- **A6 (supuesto):** resaltado del visor con `tree-sitter` o `syntect`; se decide en la story del visor (no afecta al resto).
- **A7:** IME CJK real sin verificar; no bloquea (usuario escribe en español).
