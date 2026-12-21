# Stories del MVP
Orden = ejecución (A3: workspace → 1 terminal con `claude` → persistencia → pestañas/paneles → helper/árbol → visor). Estado: ver la tabla de PROJECT-STATE.md (fuente de verdad); aquí `completada`.

| # | Story | Cubre | Depende de | Estado |
|---|---|---|---|---|
| 01 | [workspace-crates](01-workspace-crates.md) | §6, licencias | — | completada |
| 02 | [fase-cero-tmux](02-fase-cero-tmux.md) | FR-1,2,3 | — | completada |
| 03 | [ventana-primer-frame](03-ventana-primer-frame.md) | NFR-1,6 | 01 | completada |
| 04 | [core-ptyio-conpty](04-core-ptyio-conpty.md) | FR-8 base | 01,02 | completada |
| 05 | [terminal-claude-gpui](05-terminal-claude-gpui.md) | FR-7,8, NFR-1,2,3 | 02,03,04 | completada |
| 06 | [compat-tui-rendimiento-terminal](06-compat-tui-rendimiento-terminal.md) | FR-8, NFR-5 | 05 | completada |
| 07 | [estado-reenganche](07-estado-reenganche.md) | FR-9 parcial | 05 | completada |
| 08 | [pestanas-proyecto](08-pestanas-proyecto.md) | FR-4 | 07 | completada |
| 09 | [paneles-divisiones](09-paneles-divisiones.md) | FR-7, NFR-4 | 08 | completada |
| 10 | [persistencia-layout](10-persistencia-layout.md) | FR-9, NFR-7 | 09 | completada |
| 11 | [recuperar-claude-continue](11-recuperar-claude-continue.md) | FR-10 | 10 | completada |
| 12 | [helper-listtree-watch](12-helper-listtree-watch.md) | FR-5 base (A1) | 01 | completada |
| 13 | [arbol-archivos](13-arbol-archivos.md) | FR-5 | 08,12 | completada |
| 14 | [visor-codigo](14-visor-codigo.md) | FR-6 | 10,13 | completada |
| 15 | [cierre-mvp-nfr](15-cierre-mvp-nfr.md) | NFR-1..7 | 01–14 | completada |
| 16 | [cierre-defectos-qa15](16-cierre-defectos-qa15.md) | defectos QA 15, backlog v1 | 15 | completada |

La 12 es independiente y puede adelantarse en paralelo a 03–11.

## Stories v1 (18–38)
Partición del Architect con 4 divisiones del PM (ver abajo). Máximo 2 stories a la vez. Estado: ver PROJECT-STATE.md (fuente de verdad). Reglas comunes: toda story que pase datos a tmux/wsl añade casos a `tests/wsl_hostile.rs`; todo lo visual cumple NFR-8/9 y QA lo verifica con capturas; nada obliga a migrar el estado del usuario (`agm` interno se queda, S30); FR-14 fuera (v2); las pruebas de hooks/instalador nunca tocan el `~/.claude/settings.json` real.

| # | Story | Hito | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|---|
| 18 | [spike-a2-permisos-stdout](18-spike-a2-permisos-stdout.md) | v1-01 | A2/A8, R7 | — | 19 | completada |
| 19 | [deuda-ux-sesiones-gate](19-deuda-ux-sesiones-gate.md) | v1-01 | FR-25 a,b,(c) gate | 16 | 18 | completada |
| 20 | [deuda-ux-paleta-teclado](20-deuda-ux-paleta-teclado.md) | v1-01 | FR-25 c | 19 | 18 (si aún corre) | completada |
| 21 | [agm-theme-tokens](21-agm-theme-tokens.md) | v1-02 | FR-21, NFR-8/9 | 20 | 18 (si aún corre) | completada |
| 22 | [fuentes-syntect-latencia](22-fuentes-syntect-latencia.md) | v1-02 | FR-21, FR-23 (syntect), A10 | 21 | — | completada |
| 23 | [marco-rediseno-migracion](23-marco-rediseno-migracion.md) | v1-02 | FR-22, NFR-9 | 21, 22 | — | completada |
| 24 | [estados-vacios-movimiento](24-estados-vacios-movimiento.md) | v1-02 | FR-22, NFR-6/10 | 22, 23 | — | completada |
| 25 | [arbol-visor-paleta-rediseno](25-arbol-visor-paleta-rediseno.md) | v1-03 | FR-23 | 20, 22, 23 | 26 o 27 | completada |
| 26 | [helper-hooks-receptor](26-helper-hooks-receptor.md) | v1-03 | FR-11 hooks, R9/R10 | 12 (y 18 para fixtures) | 25 | completada |
| 27 | [helper-git-agents](27-helper-git-agents.md) | v1-03 | FR-11 git/agents | 12 | 25 | completada |
| 28 | [estado-sesiones-panel-modelo](28-estado-sesiones-panel-modelo.md) | v1-04 | FR-12 modelo | 26, 27 | 24/25 (backend, sin UI) | completada |
| — | **Puerta estética (no es código)** | v1-04 | S32c, S40 | 21–24 | — | completada |
| 29 | [panel-global-ui](29-panel-global-ui.md) | v1-04 | FR-12 UI, FR-24 | 28, 24, puerta | — | completada |
| 30 | [bandeja-permisos](30-bandeja-permisos.md) | v1-05 | FR-13 | 29, 18 | — | completada |
| 31 | [notificaciones-windows](31-notificaciones-windows.md) | v1-06 | FR-15, A12 | 29 | 30 solo si no comparten ficheros | completada |
| 32 | [integracion-agf](32-integracion-agf.md) | v1-07 | FR-16, git en UI | 27, 23, 25 | 33 | completada |
| 33 | [editor-core](33-editor-core.md) | v1-08 | FR-17 núcleo, R11 | 12, 14 | cualquiera (backend) | completada |
| 34 | [editor-ui](34-editor-ui.md) | v1-08 | FR-17 UI | 33, 25, 20 | — | completada |
| 35 | [vigilante-arbol-windows](35-vigilante-arbol-windows.md) | v1-09 | FR-19 | 12, 13 | 36 | completada |
| 36 | [rendimiento-vsync-frio](36-rendimiento-vsync-frio.md) | v1-09 | FR-19 (A11) | 22, 23 | 35 | completada |
| 38 | [barra-titulo-personalizada](38-barra-titulo-personalizada.md) | v1-08b | FR-26 (S54) | 23, 30 (31 ya integrada) | — | completada |
| 37 | [cierre-v1-nfr](37-cierre-v1-nfr.md) | v1-09 | NFR-1/4/6/8/9/10, capturas | 18–36, 38 | — | completada |

**Puerta estética (v1-04, previa a la 29):** el UX produce maqueta/capturas del panel global sobre los tokens de las 21–24; el usuario las aprueba antes de empezar la 29. La 28 (backend) no espera la puerta.

**Particiones/renumeración del PM respecto a la propuesta del Architect (que iba de 18 a 33):** la 19 se parte en 19 (sesiones/gate/modo copia) y 20 (paleta/fuzzy/teclas muertas); la 20 del Architect se parte en 21 (crate de tokens + NFR-8/9) y 22 (fuentes, `syntect`, puerta de latencia); la 21 se parte en 23 (marco + migración de literales) y 24 (estados vacíos + animación); la 23 se parte en 26 (hooks) y 27 (git/agents). Las demás se desplazan: 24→28, 25→29, 26→30, 27→31, 28→32, 29→33, 30→34, 31→35, 32→36, 33→37. La presentación de git (rama, marcas) pasó a la 32 porque la 27 es sin UI.

**Paralelismo sugerido (máx. 2):** (18 ∥ 19) → 20 → 21 → 22 → 23 → 24; 25 ∥ 26, luego 27 (o 27 ∥ 25); 28 puede solaparse con 24/25; puerta estética → 29 → 30 → 31; 32 ∥ 33 → 34; 35 ∥ 36; la 38 (barra de título, S54) va tras la 30 y antes de la 37 (no comparte ficheros con 35/36, puede ir en paralelo con ellas); → 37. Una pareja solo es paralela si no toca los mismos ficheros (p. ej. 23 y 25 comparten `agm-ui`, no van juntas).

Fuera de v1: FR-14 (coste/tokens) y FR-18 (PTYs en el helper), v2.

## Decisiones y supuestos (PM)
- S15 (PM): A1 aceptada; el helper (solo `ListTree`/`Watch`, protocolo v1 con `Hello`) está en el MVP (story 12).
- S16 (PM): A2 (decisión por stdout del hook `PermissionRequest`) se verifica con un spike pequeño como primera story v1, antes de FR-13; no bloquea el MVP.
- S17 (PM): A6 = `syntect` por defecto (Rust puro, MIT); solo se cambia a `tree-sitter` si no cumple (story 14).
- S18 (PM): A4/A5 aceptadas (un helper por distro y sesión; instalación por script manual); A7 no bloquea.
- S19 (PM): los terminales son siempre WSL+tmux; una carpeta Windows `C:\x` se abre con cwd `/mnt/c/x`. El árbol de carpetas Windows se lee en proceso.
- S20 (PM): Fase cero (02) se entrega como script + conf en `tmux/` del repo, independiente de la app.
- S21 (PM): NFR-6 se acepta en MVP (< 1 % con n ≥ 3); si falla, el parche de vsync sube al MVP como story 16.
- S22 (PM): la medición de latencia usa el modo interno QPC (S11); `ime-test.ps1` pasa a `bench/`.

## Backlog (sin trocear)
v1 (producto): spike de decisión del hook (A2) · helper: hooks/git/status line (FR-11) · panel global de estado (FR-12) · bandeja de permisos (FR-13) · coste/tokens (FR-14) · notificaciones (FR-15) · integración `agf` (FR-16) · edición ligera (FR-17) · parche vsync de GPUI (da margen a NFR-2/3: app p50 9,6-10,0 ms, «Pasa en el límite»).
v2: PTYs en el helper (FR-18) · pulido de rendimiento (FR-19).

### Backlog v1 consolidado de observaciones abiertas de QA 05-16 (story 16)
Fuente entre paréntesis (`docs/qa/NN.md`). Lo ya resuelto (advisories, `test-hooks`, harness por PID, helper `max` 16 MiB, `Get-Tree`/PID reutilizados, `conpty_wsl`, log atómico, aviso de recuperación, ratios acotados, tipos de trama, FIFO) no se repite.

Terminal y entrada
- Fuente de respaldo Nerd Font/Powerline: con Cascadia Mono salen cajas en el prompt; decidir fuente de respaldo (solo figura como limitación en `docs/compat-tui.md`) (15).
- OSC 52 sin tope de tamaño del portapapeles (06 #2).
- Selección por arrastre que empieza en un terminal y termina fuera deja tmux en modo copia hasta `q`; reproducido 4/4 (09 #1; la 10 no lo recogió).
- Alt+Shift+flechas usa un lienzo ficticio 1000x1000 en `focus_dir` e ignora `MIN_PANE`/`SEP` reales; split/close síncronos en origen ya resueltos en la 09 r2 (09).
- `INPUT_BLOCKED` es un `static` global: atarlo al ciclo de vida (Drop) de la paleta/modal; con varias ventanas dejaría el terminal mudo (14).
- Ctrl+P de la paleta pisa readline (historial previo) (14).
- Costuras de 1 px en los bloques U+2580..259F (logo de `claude`) (06 #4).

Layout y persistencia
- Título de pestaña derivado del sufijo de `session` (`p3` -> `p3 #2` al cerrar el panel 0): no derivarlo cuando hay paneles (09 #2).
- Reutilizar el nombre de una sesión recién cerrada compite con su `kill-session` en segundo plano: excluir el nombre mientras el kill esté en vuelo (09 #3).
- Cerrar la pestaña deja vivas las sesiones de los paneles extra (09).
- `ratio:-5` se acota (clamp a 0,05) en vez de caer a 1 panel: documentarlo en architecture (10); `state.json` con JSON malformado (p. ej. `NaN`) sigue descartando todo a `.bad` (10).
- `kill-session` con timeout no verificado con un cuelgue real; `save_now` síncrono en el hilo de UI (10, 14).
- Tope de 32 paneles sin prueba interactiva; arrastre en varias pantallas/DPI mixtos sin probar; ventana vuelve con 1-4 px de diferencia en monitor secundario (09, 10).
- Con arranque de todas las pestañas la RAM crece ~9,8 MB por panel: valorar tope o arranque diferido (10).
- `to_wsl` descarta el nombre de distro (`kill`/`to_windows` ya respetan `config.toml` vía `main.rs::distro()`) (08, 16 #2).
- `--session`/`--cmd` de CLI se persisten en `state.json`; `state.json.bad` se sobrescribe en cada corrupción; `vendor/conpty` no versionado (07 #2, #3, #5).
- Recuperación: el umbral de 15 s cuenta desde el lanzamiento (con "No, exit" pasados 15 s la sesión muere sin fallback); sin escalonado de 10 `claude --continue` simultáneos (11 #2, #6).

Helper, árbol y visor
- Reintento del helper sin instalar cada 3 s (backoff hasta 8 s ya existe para el Hello fallido) (13).
- CPU del árbol Windows en ráfagas sobre carpetas ignoradas (~15-19 % de un núcleo mientras dura la ráfaga): el vigilante es recursivo y filtra después; filtrar antes o vigilar por directorio (13, 15).
- `drain` reconstruye por snapshot en cola (13).
- Fuzzy sin normalización de acentos; listado y fuzzy en el hilo de UI; visor a media anchura sin teclado ni scroll horizontal; atribución de Oniguruma (14).
- `treeopen:<ruta/anidada>` del arnés no abre archivos de subcarpetas sin expandir (14, solo arnés).

Rendimiento y medición
- NFR-1: p95 de arranque 259-329 ms y con carga el p50 sube (QA 13: 585-622 ms con 3 pestañas); medir arranque en frío real tras reiniciar Windows (15 #2, #7).
- NFR-5: paradas `max_frame_ms` de 300-340 ms en 8 de 20 repeticiones del Dev (una de 105 ms en la QA): investigar «sin artefactos» (15 #1).
- NFR-4: dejar escrito en PRD/architecture §6 que la referencia es Private WS (el Working Set sumado da ~712 MB por páginas compartidas) (15 #3).
- NFR-7 tras `kill-server` cuenta el aviso de recuperación como «contenido visible»; medir hasta que `claude --continue` esté listo (15 #4).
- Receta de latencia: usar una carpeta ya confiada por `claude` (si no, 20 timeouts) y decirlo en `bench/README.md` (15 #10).
- `startup.ps1`, `idle.ps1`, `ram.ps1`, `altscreen/visual/throughput.ps1` aún no fijan `LOCALAPPDATA` de prueba (solo `compat.ps1`, `ime-test.ps1` y `mvp.ps1` lo hacen desde la story 16) (07 #4, 15 #6).
- `ime-test.ps1` calcula `$realHash` y no lo compara; `agm-none-restore-dev16.json` tiene `notes` antiguas ("3 proyectos"): regenerar; `CountClaude` cuenta el `bash -lc` de recuperación aunque `claude` haya salido (usar `pane_current_command`); `mvp.ps1` falló 1/4 con 49 sesiones tmux (esperar 10 paneles estables); `wsl_hostile` falló 1 vez con `cargo test` de WSL en paralelo (16 #3-#6).
- `cargo deny check` necesita la base RustSec (red en la primera ejecución) y avisa `license-not-encountered`: podar permisos sin uso (15 #8).

Pendiente manual del usuario (no es backlog de código; `docs/qa/15.md`): `compat.ps1` con y sin `-Tmux` en escritorio desbloqueado, `ime-test.ps1` y teclas muertas/AltGr, visor con teclado real, `wsl --shutdown` real y arranque en frío, reinstalar el helper (`scripts/install-helper.sh`).

## Stories v1.1 (39–50)
Observaciones de uso (PRD §2b, architecture §9, S56–S81). Orden: (39 ∥ 40) → (41 ∥ 43) → (42 ∥ 44) → (45 ∥ 46) → 47 → 48 → 49 → 50. Máximo 2 stories a la vez. La 39 es corta y prioritaria (consola `wsl.exe`). La 49 es opcional (spike). Reglas comunes: limpieza de residuos de Windows (CLAUDE.md) y puertas NFR-1/2/6 y RAM en cada story.

| # | Story | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 39 | [bugs-consola-insignia-orden](39-bugs-consola-insignia-orden.md) | FR-31,32,33 | — | 40 | completada |
| 40 | [shell-por-defecto-abrir-claude](40-shell-por-defecto-abrir-claude.md) | FR-27 | — | 39 | completada |
| 41 | [terminales-lista-y-mas](41-terminales-lista-y-mas.md) | FR-28 | 40 | 43 | completada |
| 42 | [terminales-cierre-confirmado](42-terminales-cierre-confirmado.md) | FR-28 | 41 | 44 | completada |
| 43 | [folders-store-recientes](43-folders-store-recientes.md) | FR-29/30 (núcleo) | 39 | 41 | completada |
| 44 | [menu-archivo-favoritos](44-menu-archivo-favoritos.md) | FR-29,30,27 | 40, 43 | 42 | completada |
| 45 | [externas-operables-sin-obsoletas](45-externas-operables-sin-obsoletas.md) | FR-34 | — (tras 39 si tocan `panel_view.rs`) | 46 | completada |
| 46 | [fsops-helper-y-local](46-fsops-helper-y-local.md) | FR-35 (núcleo) | — | 45 | completada |
| 47 | [arbol-operaciones-ui](47-arbol-operaciones-ui.md) | FR-35 | 46, 39 | — | completada |
| 48 | [portapapeles-windows-y-drop-externo](48-portapapeles-windows-y-drop-externo.md) | FR-35 | 47 | — | completada |
| 49 | [spike-arrastre-hacia-explorador (opcional)](49-spike-arrastre-hacia-explorador.md) | FR-35 | 48 | — | completada |
| 50 | [cierre-v1-1-nfr](50-cierre-v1-1-nfr.md) | FR-27…35, NFR | 39–48 | — | completada |

## Stories v1.2 (51–68)
Mejoras de uso (PRD §2c, architecture §10, S85–S140). Máximo 2 cadenas a la vez; QA focalizado y SIN NFR por story (S84); la 66 (cierre, FR-45) es la única que mide. Reglas comunes: limpieza de residuos de Windows (CLAUDE.md).

**Cadenas paralelas (poco solape de archivos):**
- **Cadena X (tema/editor/visor):** 51 → 53 → 55 → 57 → 58 → 62 → 64 → 65.
- **Cadena Y (terminales/portapapeles/helper):** 52 → 54 → 63 → 56 → 59 → 60 → 61.
- Luego 68 (recarga de archivos cambiados en disco, FR-50; tras 62, toca `code_view`; puede ir al final de la cadena X o en paralelo con la Y) y después 67 (menú Ayuda y manual; documenta todo lo anterior, menú y vista pueden adelantarse pero el contenido se cierra tras la 65 y debe documentar la 68) y después 66 (cierre) con todo fusionado. FR-37 (52) arranca el primer día junto a 51.

**Archivos compartidos entre cadenas (rebase del segundo en fusionar):**
- `crates/agm-theme/src/{token,dark,contrast}.rs`: 51, 53, 62, 64 (X) — solo añaden tokens/pares al final de las listas; en Y solo 54 (sin tokens nuevos).
- `crates/agm-ui/src/tabs.rs` (R27): 51 (botones), 52, 55, 56, 57, 60, 61, 62, 64 — regiones distintas (botones; teclas/gate; apertura; `render_panes`; composición del `body`; foco/paste; drop; vista especial). 56 y 57 tocan la composición del cuerpo: no fusionarlas a la vez.
- `crates/agm-ui/src/term_view.rs`: 52, 60, 61 (todas en Y, en serie).
- `crates/agm-ui/src/code_view.rs` y `code_view/editing.rs`: 52 (dismiss de diálogos), 55, 58, 62, 68 (banda y `extwatch.rs`; después de 62) — 52 (Y) toca solo `open_dialog`/`dismiss`; el resto en X.
- `crates/agm-core/src/state.rs`: 56 (Y, `LayoutState.maximized`), 57 y 64 (X, `tree_w`, `split`, `usage`): campos aditivos independientes.
- `crates/agm-proto/src/lib.rs` y `agm-helper`: 62 (X, `ignored_dirs`) y 63 (Y, `usage`): secciones distintas.
- `crates/agm-ui/src/winclip.rs`/`agm-core::pathfmt`: 59 → 60 → 61 (Y).

| Story | Título | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 51 | [tokens-boton-y-controles](51-tokens-boton-y-controles.md) | FR-44 | — | 52 (cadena Y) | completada |
| 52 | [recuperar-terminal](52-recuperar-terminal.md) | FR-37 | — | 51 (tabs.rs: regiones distintas) | completada |
| 53 | [iconos-color-por-tipo](53-iconos-color-por-tipo.md) | FR-40 | 51 (tokens de tema; solo regiones nuevas) | 54, 56 (cadena Y) | completada |
| 54 | [resaltado-lenguajes](54-resaltado-lenguajes.md) | FR-42 | — | 53, 55 (cadena X) | completada |
| 55 | [editor-siempre-edicion-e-ibeam](55-editor-siempre-edicion-e-ibeam.md) | FR-38, FR-39 | 53 | 52 (cadena Y) | completada |
| 56 | [maximizar-y-navegar-terminales](56-maximizar-y-navegar-terminales.md) | FR-36 | 51 (estilo de botón), 52 (misma zona de tabs.rs) | 55 (cadena X) | completada |
| 57 | [divisores-redimensionables](57-divisores-redimensionables.md) | FR-43 (a, c) | 55 (zona del visor), 56 si ya fusionada (body de tabs.rs) | 58 solo después; con cadena Y sí | completada |
| 58 | [soft-wrap-editor](58-soft-wrap-editor.md) | FR-43 (b) | 57, 55 | 54 (otra cadena); no con 57 en la misma sesión | completada |
| 59 | [pegar-imagen-nucleo-y-arbol](59-pegar-imagen-nucleo-y-arbol.md) | FR-41 (a), base de FR-47 | 52 | 60 no; con cadena X sí (56/57/58 no tocan winclip) | completada |
| 60 | [pegar-en-terminal-y-editor](60-pegar-en-terminal-y-editor.md) | FR-41 (b, c) | 52, 59 | 61 no (mismo term_view.rs); cadena X sí | completada |
| 61 | [arrastrar-archivos-a-terminal](61-arrastrar-archivos-a-terminal.md) | FR-47 | 59, 60 | 62 (cadena X) | completada |
| 62 | [decoracion-git-arbol-y-visor](62-decoracion-git-arbol-y-visor.md) | FR-48 | 53 (tokens/iconos), 55 (cabecera del visor) | 61 (cadena Y) | completada |
| 63 | [uso-ia-helper-y-cache](63-uso-ia-helper-y-cache.md) | FR-46 (datos) | — | cualquier story de la cadena Y (no toca UI; solo `agm-helper`/`agm-proto`) | completada |
| 64 | [uso-ia-panel-tab-uso](64-uso-ia-panel-tab-uso.md) | FR-46 (tab Uso) | 63, 51, 62 (tokens y botones; tabs.rs) | 65 no; cadena Y | completada |
| 65 | [uso-ia-tab-trabajo](65-uso-ia-tab-trabajo.md) | FR-46 (tab Trabajo) | 64 | — (última de la cadena X antes del cierre) | completada |
| 68 | [recarga-externa-editor](68-recarga-externa-editor.md) | FR-50 | 55, 58, 62 | cadena Y (no toca term_view/winclip); no con otra story de code_view | completada |
| 67 | [menu-ayuda-manual-usuario](67-menu-ayuda-manual-usuario.md) | FR-49 | 51–65, 68 (contenido definitivo tras 65 y 68) | — (toca tabs.rs) | completada |
| 66 | [cierre-v1-2-nfr](66-cierre-v1-2-nfr.md) | FR-45 (y FR-36…50) | 51–65, 67, 68 | — | completada |

## Deuda residual de v1.2 (story 66)
Detalle, causas y fuentes (`docs/qa/51…68.md`) en `docs/v1-2-resultados.md` §4; checklist manual del usuario en §6. Sin trocear:
- **B1** NFR-1 «ventana visible» +35 ms (+20 %) frente a v1.1 sin cambio en primer fotograma ni «ready»: bisecar (stories 51/53/54/GPUI). **B2** CPU en reposo con repo de 20 k (n ≥ 3). **B3** repetir NFR-6/7 con el helper de v1.2 instalado.
- ~~Multiselección en el árbol (FR-47 AC1)~~ (cubierta por v1.4, stories 76–79) · UNC de otra distro WSL (61 D3) · confirmación de pegado multilínea (60 O1) · Ctrl+V con alt-screen (`#{alternate_on}`, 60 O2) · tablas del manual sin alinear (67 D5/D6) · banda de recarga recortada con visor < 250 px (68 D3) · `ConPty::write` bloqueante (52 O4) · banda de modo copia sobre la última fila (52 O3) · rutas relativas al proyecto y no al cwd (61 O2) · ajuste de línea sin paleta ni `Alt+Mayús+Z` documentado (58) · «Trabajo»: rango, carga secuencial, helper antiguo (64/65) · glifo YAML (53 O1) · ventana estrecha: árbol 50 % vs mínimos (56/57/60) · docs: FR-43(c) `min(50 %, ventana − mínimos)` y PRD sobre ignorados (62 O1).
- Estado: la 66 está **hecha** a falta de QA; las mediciones no detectaron regresión de RAM/CPU/latencia/restauración (NFR-1 con la salvedad B1).

## v1.3 — barras de desplazamiento e imágenes (FR-51…57; `docs/prd.md` §2d, `docs/architecture.md` §11)
Orden = ejecución, máx. 2 ciclos simultáneos: ola 1 = 69 ∥ 71; ola 2 = 70 ∥ 73; ola 3 = 72 ∥ 74; ola 4 = 75. La 70 va antes que la 74 porque ambas tocan `code_view.rs`; la 72 y la 74 no solapan (`term_view.rs`/`main.rs` frente a `code_view/`). Rendimiento solo en la 75 (S84).

| Story | Título | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 69 | [barra-nucleo-y-arbol](69-barra-nucleo-y-arbol.md) | FR-51, FR-52 | — | 71 | completada |
| 70 | [barra-editor-manual-uso](70-barra-editor-manual-uso.md) | FR-53 | 69 | 73 | completada |
| 71 | [tmux-scroll-helper-y-core](71-tmux-scroll-helper-y-core.md) | FR-54 (base) | — | 69 | completada |
| 72 | [barra-terminal](72-barra-terminal.md) | FR-54 | 69, 71 | 74 | completada |
| 73 | [imagen-nucleo-decodificacion](73-imagen-nucleo-decodificacion.md) | FR-55/56 (base) | — | 70 | completada |
| 74 | [visor-imagenes-ui](74-visor-imagenes-ui.md) | FR-55, FR-56 | 69, 70, 73 | 72 | completada |
| 75 | [cierre-v1-3-nfr](75-cierre-v1-3-nfr.md) | FR-57 (y FR-51…56) | 69–74 | — | completada |

## Deuda residual de v1.3 (story 75)
Detalle, cifras y fuentes (`docs/qa/69…74.md`) en `docs/v1-3-resultados.md` §5; checklist manual del usuario en §7. Sin trocear:
- **D1** la barra de la terminal se enciende/apaga con cada consulta durante salida continua: +7,5 pts de CPU con 6 terminales escribiendo (no pasar a `Full` por historial nuevo al fondo). **D2** con el helper de v1.2 la barra de la terminal va degradada (reinstalar el helper al instalar v1.3). **D3** RAM retenida por el controlador D3D11 tras cerrar una imagen ≈ 2 × textura (hasta +247 MB), sin crecer: FR-56 AC4 «acotado» (bandas o `TEX_MAX_PIXELS` 16 MP). **D4** cabecera de imagen estrecha recorta el nombre a «.».
- R38 resuelto en la 75 (`thumbnail_exact`: pico 1,8 GB → 0,85 GB con 100 MP; tope de 100 MP mantenido). B0 NFR-4 absoluto «Marginal» (197,3 MB, +0,2 frente a v1.2). B3 sigue (NFR de release con el helper instalado).
- De QA 69–74: OLE desde el Explorador sobre la franja · DPI ≠ 100 % · `claude` real con la barra · `STAT` aditivo en el helper (cambio del mismo tamaño sin watch) · caché de la última decodificación (doble clic) · `Cancel` fuera de modo copia entra/sale (71) · banda lenta con helper caído y soltar perdido (72) · SVG con sombra de grupo ≥ 3000 px rechazado y texto SVG con fuentes del sistema sin verificar (73) · clic derecho sobre la franja sin menú (decisión, 69).
- Estado: la 75 está **hecha** a falta de QA; sin regresión de NFR-1/2/4/6/7/10 frente a v1.2, 0 wakeups y 0 consultas de tmux en reposo con barras, sin crecimiento de RAM en 50 ciclos de imagen.

## v1.4 — multiselección en el árbol (FR-58…64; `docs/prd.md` §2e, `docs/architecture.md` §12)
Orden = ejecución, máx. 2 ciclos simultáneos: ola 1 = 76 ∥ 77 (la 76 toca `tree_view.rs`, `agm-core::treesel`, `agm-theme`; la 77 `agm-proto`/`agm-fsops`/`agm-helper`/`treeops`; sin solape); ola 2 = 78 (UI de lotes, menú y arrastre); ola 3 = 79. Rendimiento solo en la 79 (S84).

| Story | Título | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 76 | [seleccion-modelo-y-gestos](76-seleccion-modelo-y-gestos.md) | FR-58, FR-62 (poda), FR-63 (ámbito) | — | 77 | completada |
| 77 | [lotes-motor-y-planes](77-lotes-motor-y-planes.md) | FR-59/60/62 (núcleo) | — | 76 | completada |
| 78 | [lotes-ui-menu-arrastre](78-lotes-ui-menu-arrastre.md) | FR-59…63 | 76, 77 | — | completada |
| 79 | [cierre-v1-4-nfr](79-cierre-v1-4-nfr.md) | FR-64 (y FR-58…63) | 76–78 | — | completada |

## Deuda residual de v1.4 (story 79)
Detalle, cifras y fuentes (`docs/qa/76…78.md`) en `docs/v1-4-resultados.md` §5; checklist manual del usuario en §7. Sin trocear:
- **Resuelto en la 79**: `treeops::reduce_rels` era O(n²) (850 ms de hilo de UI con 2 000 elementos al soltar/borrar; ~5 s con 5 000) → O(n·profundidad); `ask_delete` con índice por ruta. Con 2 000 y 5 000 archivos el ping de UI máximo pasa de 852 ms a 11 y 34 ms.
- **Plan B `All{except}` (R44): NO hace falta.** Ctrl+A 2,7 ms y Mayús+clic extremo a extremo 2,1 ms con 50 000 filas.
- **E1** NFR-7 (restauración de 10 paneles) midió 2,23 s tanto en v1.3 como en v1.4 (objetivo < 2 s; 1,34 s en la 75): deriva del host de hoy, sin regresión (−4 ms); repetir con el host en reposo. **E2** NFR-4 absoluto «Marginal» (197,0 MB) como en v1.3. **B3** sigue: las cifras de release usan el helper instalado (antiguo, sin `keep_going`).
- **E3** una de dos pruebas de mover 2 000 archivos en raíz de **Windows** tuvo un parón de UI de 93 ms (y otro de 975 ms en la primera ventana, al arrancar) no reproducido en la repetición (máx. 10,8 ms); probable antivirus/caché tras crear los archivos. Sin atribuir.
- **E4** el borrado por la **Papelera de Windows** de 2 000 elementos no se midió (para no llenar la Papelera del usuario); solo WSL (definitivo) y el mover en Windows. Medir con el usuario (checklist §7).
- De QA 76–78: ámbito de la selección con **dos pestañas** (el «+» abre el selector nativo; solo por código) · `copied_flags` por nombre único con **enlaces simbólicos padre WSL↔Windows** (heurística, 77 riesgo 1) · HDROP de 1 y 5 elementos y proyectos WSL como UNC hacia el Explorador (solo 3 y 209 probados) · fallidos de «cortar entre proyectos» no se seleccionan en el árbol de destino (78) · carpeta destino de `drag_over` indistinguible si ya está seleccionada (78) · `prune_hidden`: colapsar una carpeta foco con hijos seleccionados deja la selección vacía (76, válido) · DPI ≠ 100 %.
- Heredados de v1.3 que siguen: D1 (barra de terminal con salida continua), D2 (reinstalar el helper), D3 (RAM retenida por D3D11), D4 (cabecera de imagen estrecha), OLE desde el Explorador sobre la franja, `claude` real con la barra.
- Estado: la 79 está **hecha y con QA aprobada** (`docs/qa/79.md`); sin regresión de NFR frente a v1.3 y 0 wakeups con 1 000 elementos seleccionados.

## v1.5 — enlaces de ruta en la terminal, Ctrl+clic (FR-65…70; `docs/prd.md` §2f, `docs/architecture.md` §13)
Orden = ejecución, máx. 2 ciclos simultáneos: ola 1 = 80 ∥ 81 (la 80 toca `termlink`/`shellopen`/`tabs`/`code_view`; la 81 `agm-proto`/`agm-helper`/`helper_client`/`tree`/`tmuxscroll`/`linkcheck`; solo coinciden en la línea `mod` de `agm-core/src/lib.rs`); ola 2 = 82 (gesto en `term_view.rs`); ola 3 = 83. Rendimiento solo en la 83 (S84).

| Story | Título | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 80 | [enlaces-detector-y-apertura](80-enlaces-detector-y-apertura.md) | FR-65 (núcleo), FR-67, FR-69 (URLs) | — | 81 | completada |
| 81 | [enlaces-stat-cwd-helper](81-enlaces-stat-cwd-helper.md) | FR-65 (existencia y cwd) | — | 80 | completada |
| 82 | [enlaces-gesto-terminal](82-enlaces-gesto-terminal.md) | FR-66, FR-68, FR-69 (OSC 8) | 80, 81 | — | completada |
| 83 | [cierre-v1-5-nfr](83-cierre-v1-5-nfr.md) | FR-70 (y FR-65…69) | 80–82 | — | completada |

## Deuda residual de v1.5 (story 83)
Detalle, cifras y fuentes (`docs/qa/80…82.md`) en `docs/v1-5-resultados.md` §5; checklist manual del usuario en §7. Sin trocear:
- **Sin regresión de NFR frente a v1.4** salvo una diferencia a vigilar (**D1**): NFR-2 total +0,24 ms de media (1,585 → 1,824 ms; +4 % sin la serie ruidosa; ≪ 10 ms). 0 wakeups con y sin terminales; detección 9 µs (500 columnas) / 27,5 µs (4 filas × 500) frente a < 1 ms; hover continuo con Ctrl: 0 wakeups y como máximo 1 trabajo y 1 `stat` en vuelo por panel; `if-shell` de `agm.conf` +4,4 ms por servidor tmux nuevo.
- **E1** NFR-7 con el host en reposo: 2,40 s (v1.4) y 2,32 s (v1.5), «Marginal» (< 2 s no se cumple; 1,34 s en la 75); la hipótesis «solo carga del host» de la 79 queda descartada como causa única → investigar como regresión de entorno. **E2** NFR-4 absoluto «Marginal» (197,1 MB). **B3** sigue: cifras de release con el helper instalado (antiguo, sin `stat`/`Cwd`).
- **D2** el cursor de mano persiste tras soltar Ctrl sin mover el ratón (límite de GPUI/Windows). **D3** sin contador permanente de comprobaciones en vuelo (solo parche temporal `bench/s83-linkbench.patch`).
- De QA 80–82: `claude` real, helper lento en real, carpeta/PNG en real, modo copia/scrollback en real, tmux < 3.4, OSC 8 con destino distinto del texto (propio del estándar), `~` sin resolver en modo `wsl.exe` / helper antiguo.
- Heredados de v1.3/v1.4: D1 barra con salida continua, D2 reinstalar el helper, D3 RAM por D3D11, D4 cabecera de imagen estrecha, E3/E4 de la 79, ámbito con dos pestañas, DPI ≠ 100 %.
- Estado: la 83 está **completada** (QA aprobada); v1.5 completa a falta del checklist manual del usuario (ahora en `docs/checklist-manual.md`).

## v1.6 — fluidez, robustez y salud (FR-71…80; `docs/prd.md` §2g, `docs/architecture.md` §14)
Orden = ejecución, máx. 2 ciclos simultáneos: ola 1 = 84 (sola: `cargo fmt` único); ola 2 = 85 ∥ 86 (división de archivos, sin cambio de comportamiento); ola 3 = 87 ∥ 88; ola 4 = 89 ∥ 90; ola 5 = 91 ∥ 92; ola 6 = 93 ∥ 94; ola 7 = 95 (∥ 96 si aplica); ola 8 = 97. QA focalizado y SIN NFR por story (S84); la 97 (cierre, FR-80) es la única que mide y reinstala antes el helper (B3). La 96 es condicional: solo si la prueba real del toast (87) falla. Estado real: tabla de PROJECT-STATE.md.

| # | Story | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 84 | [check-fmt-lints](84-check-fmt-lints.md) | FR-78 | — | — (sola) | completada |
| 85 | [dividir-tabs](85-dividir-tabs.md) | FR-79 (a) | 84 | 86 | completada |
| 86 | [dividir-term-view](86-dividir-term-view.md) | FR-79 (a, b) | 84 | 85 | completada |
| 87 | [panico-mutex-toast](87-panico-mutex-toast.md) | FR-76 | 85, 86 | 88 | completada |
| 88 | [arbol-wsl-incremental](88-arbol-wsl-incremental.md) | FR-72 | 84 | 87 | completada |
| 89 | [terminal-pintado-cache](89-terminal-pintado-cache.md) | FR-73 (P3, P4, P6) | 86, 87 | 90 | completada |
| 90 | [helper-conexion-robusta](90-helper-conexion-robusta.md) | FR-75 (R1, R7) | 88 | 89 | completada |
| 91 | [terminal-io-robusto](91-terminal-io-robusto.md) | FR-73 (P8, P9), FR-75 (R3), FR-77 (R4, OSC 52) | 87, 89 | 92 | completada |
| 92 | [build-perfil-y-editor](92-build-perfil-y-editor.md) | FR-74 (a, c) | 84 | 91 | completada |
| 93 | [persistencia-robusta](93-persistencia-robusta.md) | FR-77 (R5) | 85 | 94 (si se solapan en `tabs/`, rebase del segundo) | completada |
| 94 | [apertura-asincrona](94-apertura-asincrona.md) | FR-71 | 85, 87 | 93 | completada |
| 95 | [arranque-escalonado](95-arranque-escalonado.md) | FR-74 (b) | 94 | 96 si se abrió | completada |
| 96 | [toast-plan-b-condicional](96-toast-plan-b-condicional.md) | FR-76 (R6, plan B) | 87 (solo si falla el clic en Windows real) | 95 | no abierta (condicional: decide el clic real en el toast; `docs/checklist-manual.md` A) |
| 97 | [cierre-v1-6-nfr](97-cierre-v1-6-nfr.md) | FR-80 (y FR-71…79) | 84–95 (y 96) | — | hecha (pendiente de QA focalizada) |
| 98 | [abrir-con-arbol](98-abrir-con-arbol.md) | FR-114 | — | cualquiera que no toque `tree_view/menu` | completada |

## v1.7 — temas, ajustes, manual renderizado, helper, árbol y pestañas (FR-81…94; `docs/prd.md` §2h, `docs/architecture.md` §16)
Resultados de cierre y NFR de v1.6 → v1.7 en `docs/v1-7-resultados.md`; QA de cada story en `docs/qa/<n>.md` (la 117 en `docs/qa/117.md` cuando la apruebe QA). Las stories 118–125 nacieron de peticiones del usuario, incidencias y condiciones de QA durante la ola.

| # | Story | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 99 | [tema-activo-migracion](99-tema-activo-migracion.md) | FR-81 (núcleo) | — | 101 | completada |
| 100 | [temas-claro-vscode](100-temas-claro-vscode.md) | FR-82 | 99 | 102 | completada |
| 101 | [agm-md-analisis](101-agm-md-analisis.md) | FR-92 (a) | — | 99 | completada |
| 102 | [agm-md-render](102-agm-md-render.md) | FR-92 (b) | 99, 101 | 100 | completada |
| 103 | [config-validada](103-config-validada.md) | FR-83 (núcleo) | — | 106 | completada |
| 104 | [ajustes-ui](104-ajustes-ui.md) | FR-83 (UI) | 100, 103 | 105 | completada |
| 105 | [zoom-fuente](105-zoom-fuente.md) | FR-84 | 99, 103 | 104 | completada |
| 106 | [atajos-coherentes](106-atajos-coherentes.md) | FR-90 (a) | — | 103 | completada |
| 107 | [atajos-reasignables](107-atajos-reasignables.md) | FR-90 (b) | 104, 106 | 113 | completada |
| 108 | [paleta-completa](108-paleta-completa.md) | FR-85 | 100, 106 | 115 | completada |
| 109 | [manual-renderizado](109-manual-renderizado.md) | FR-93 | 102, 106 | 114 | completada |
| 110 | [helper-autoinstalable](110-helper-autoinstalable.md) | FR-87 | — | 112 | completada |
| 111 | [diagnostico](111-diagnostico.md) | FR-86 | 110 | 116 | completada |
| 112 | [notificaciones-dnd](112-notificaciones-dnd.md) | FR-88 | 103 | 110 | completada |
| 113 | [arbol-ignorados-protocolo](113-arbol-ignorados-protocolo.md) | FR-89 (a) | — | 107 | completada |
| 114 | [arbol-filtro-patrones](114-arbol-filtro-patrones.md) | FR-89 (b) | 103, 104, 113 | 109 | completada |
| 115 | [pestanas-terminales-nombres](115-pestanas-terminales-nombres.md) | FR-91 | 100, 103 | 108 | completada |
| 116 | [manual-configuracion](116-manual-configuracion.md) | FR-91 (manual) | 104, 105, 107, 109, 110, 112, 114, 115 | 111 | completada |
| 117 | [cierre-v1-7-nfr](117-cierre-v1-7-nfr.md) | FR-94 | 99–116 | — | hecha (pendiente de QA focalizada) |
| 118 | [arbol-orden-natural-deseleccion](118-arbol-orden-natural-deseleccion.md) | petición directa (FR-33, FR-61/62) | — | — | completada |
| 119 | [arbol-aviso-oculto-por-ignore](119-arbol-aviso-oculto-por-ignore.md) | incidencia 2026-11-30 (FR-89) | 113 | — | completada |
| 120 | [arbol-boton-recargar](120-arbol-boton-recargar.md) | petición directa (árbol) | — | — | completada |
| 121 | [barra-estado-tema](121-barra-estado-tema.md) | FR-82 (condición de QA 100) | 100 | — | completada |
| 122 | [bug-caida-seis-paneles](122-bug-caida-seis-paneles.md) | bug (QA 105) | — | — | completada |
| 123 | [md-view-zoom](123-md-view-zoom.md) | FR-84, FR-92 (condición de QA 109) | 105, 109 | — | completada |
| 124 | [arbol-patrones-proyecto](124-arbol-patrones-proyecto.md) | FR-89 (condición de QA 114) | 114 | — | completada |
| 125 | [md-view-salto-linea](125-md-view-salto-linea.md) | FR-92 (QA 123 O1/O2) | 123 | — | completada |

## Deuda residual de v1.6 (story 97)
Detalle, cifras y fuentes en `docs/v1-6-resultados.md` §5; el checklist manual único y vivo es `docs/checklist-manual.md` (sustituye a las listas por versión). Sin trocear:
- **Cerradas con cifras:** D1 v1.5 (NFR-2 +0,24 ms: **no reproducida**, v1.4 1,729 ms = v1.5 1,705 ms; v1.6 +0,15 ms dentro del ruido), E3 v1.4 (mover 2 000 en Windows: ping máx. 12 ms, 0 parones), B3 (helper reinstalado antes de medir). Helper: copia de seguridad `~/.local/bin/agm-helper.pre-v1-6-2026-11-29`.
- **Justificadas:** D3 v1.3 (RAM tras cerrar una imagen de 100 MP: +247 MB plano desde el 2.º ciclo, controlador D3D11), NFR-4 (217 MB: `agcia.exe` 70 MB y el resto del árbol `wsl.exe`/`wslhost`/`OpenConsole`/`conhost`), E4 v1.4 (Papelera con 2 000: no se mide para no llenar la del usuario; checklist E).
- **Abierta: E1 NFR-7** Marginal (3,0 s con el host ocupado; nunca < 2 s tras la 75). **R64 aplicado:** el escalonado `START_POOL=4` lo empeoraba (+0,45 s frente a 10); el defecto vuelve a **10** (única modificación de producto de la 97; `AGM_START_POOL` se conserva).
- **FR-73:** CPU con 6 terminales con salida: 26,7–46,5 % (v1.5) → 10,3–12,4 % (v1.6), 0 wakeups; lock del `paint` p99 0,33 ms; RAM: `scrolling_history=0` no tiene efecto medible bajo tmux (pantalla alterna) pero acota 49,7 MB por panel si se saliera de ella.
- **Observaciones para backlog:** O-97-1 parón de ~0,4 s al pintar la terminal de una pestaña nueva (4 de 14 aperturas), O-97-2 `Mutex` de `std` injusto bajo un lector sin pausa (solo estrés), O-97-5 `cargo build -p agm-core` aislado en Windows no compila (feature `Win32_System_Registry`).
- **Manual (checklist):** clic en toast (decide la 96), reinicio con Alt+F4 y `state.json` real, «abriendo…», «Abrir con» junto a bordes, barra sin parpadeo, modo copia + «ls», cierre con PTY atascada, DPI ≠ 100 %, arranque en frío, OLE/Explorador, teclado físico.

## v1.8 — editor (FR-95…103; `docs/prd.md` §2i, `docs/architecture.md` §17)
Sin cierre con mediciones: por orden del usuario (2026-12-01, S321) el rendimiento se mide una sola vez al cierre de v1.9; la 147 es un cierre solo documental. QA focalizado por story. Oleadas (máx. 2): W1 126∥127; W2 128∥129; W3 130∥131; W4 132∥133; W5 134∥135; W6 136∥137; W7 138∥139; W8 140∥141; W9 142∥143; W10 144∥145; W11 146∥147.

**Estado (cierre documental, story 147): v1.8 cerrada en lo funcional (126–146 completadas con QA aprobada; 147 documenta manual y checklist).** Mediciones diferidas al cierre conjunto v1.7→v1.9 (story 170, S321): quedan pendientes de medir los AC de rendimiento de FR-95…101 (búsqueda en archivo < 100 ms, < 16 ms por tecla con varios cursores, 0 wakeups en reposo con diff/vista previa, RAM de 20 archivos × 1 MB, tope de memoria del historial).

| # | Story | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 126 | [atajos-v1-8-registro](126-atajos-v1-8-registro.md) | FR-95…101 | — | 127 | completada |
| 127 | [doc-undo-agrupado](127-doc-undo-agrupado.md) | FR-95/100/101/102 | — | 126 | completada |
| 128 | [busqueda-archivo-core](128-busqueda-archivo-core.md) | FR-95 | — | 129 | completada |
| 129 | [edicion-asistida-core](129-edicion-asistida-core.md) | FR-100 | 127 | 128 | completada |
| 130 | [buscar-banda-ui](130-buscar-banda-ui.md) | FR-95 | 126, 127, 128 | 131 | completada |
| 131 | [multicursor-core](131-multicursor-core.md) | FR-101 | 127, 128 | 130 | completada |
| 132 | [edicion-asistida-ui](132-edicion-asistida-ui.md) | FR-100 | 126, 129, 130 | 133 | completada |
| 133 | [archivos-abiertos-core](133-archivos-abiertos-core.md) | FR-97 | — | 132 | completada |
| 134 | [multicursor-ui](134-multicursor-ui.md) | FR-101 | 131, 132 | 135 | completada |
| 135 | [busqueda-global-protocolo](135-busqueda-global-protocolo.md) | FR-96 | — | 136 | completada |
| 136 | [archivos-pestanas-ui](136-archivos-pestanas-ui.md) | FR-97 | 127, 133, 134 | 137 | completada |
| 137 | [busqueda-global-cliente](137-busqueda-global-cliente.md) | FR-96 | 135 | 136 | completada |
| 138 | [archivos-historial-reabrir](138-archivos-historial-reabrir.md) | FR-97 | 136 | 139 | completada |
| 139 | [diff-core](139-diff-core.md) | FR-98 | — | 138 | completada |
| 140 | [busqueda-global-ui](140-busqueda-global-ui.md) | FR-96 | 126, 137, 138 | 141 | completada |
| 141 | [diff-protocolo](141-diff-protocolo.md) | FR-98 | — | 140 | completada |
| 142 | [diff-ui](142-diff-ui.md) | FR-98 | 136, 139, 141 | 143 | completada |
| 143 | [md-lineas-bloques](143-md-lineas-bloques.md) | FR-99 | — | 142 | completada |
| 144 | [vista-previa-md](144-vista-previa-md.md) | FR-99 | 126, 142, 143 | 145 | completada |
| 145 | [recarga-conserva-deshacer](145-recarga-conserva-deshacer.md) | FR-102 | 127, 136 | 144 | completada |
| 146 | [barra-horizontal-editor](146-barra-horizontal-editor.md) | FR-102 | 144 | 147 | completada |
| 147 | [manual-cierre-v1-8-doc](147-manual-cierre-v1-8-doc.md) | FR-103 | 126–146 | 146 (solo toca `docs/`) | completada |

## v1.9 — sesiones y terminal (FR-104…113; `docs/prd.md` §2j, `docs/architecture.md` §18)
Única story con mediciones: la 170 (cierre conjunto v1.7→v1.9, S340); QA focalizado en las demás. Oleadas (máx. 2): W1 148∥149; W2 150∥155; W3 151∥157; W4 152∥153; W5 154∥159; W6 158∥161; W7 156∥166; W8 160∥164; W9 162∥167; W10 163; W11 165; W12 168∥169; W13 170.

| # | Story | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 148 | [atajos-v1-9-registro](148-atajos-v1-9-registro.md) | FR-105/106/107/109/110 | — | 149 | completada |
| 149 | [transcripts-protocolo](149-transcripts-protocolo.md) | FR-104, FR-105 | — | 148 | completada |
| 150 | [capture-protocolo](150-capture-protocolo.md) | FR-109 | 149 | 155 | completada |
| 151 | [sesion-contexto-core](151-sesion-contexto-core.md) | FR-104 | 149 | 157 | completada |
| 152 | [sesion-contexto-ui](152-sesion-contexto-ui.md) | FR-104 | 151 | 153 | completada |
| 153 | [historial-sesiones-core](153-historial-sesiones-core.md) | FR-105 | 149 | 152 | completada |
| 154 | [historial-sesiones-ui](154-historial-sesiones-ui.md) | FR-105 | 148, 152, 153 | 159 | completada |
| 155 | [biblioteca-core](155-biblioteca-core.md) | FR-106, FR-111 | — | 150 | completada |
| 156 | [plantillas-prompt-ui](156-plantillas-prompt-ui.md) | FR-106 | 148, 155 | 166 | completada |
| 157 | [pegado-seguro-core](157-pegado-seguro-core.md) | FR-112 | — | 151 | completada |
| 158 | [pegado-seguro-ui](158-pegado-seguro-ui.md) | FR-112 | 157 | 161 | completada |
| 159 | [buscar-scrollback-core](159-buscar-scrollback-core.md) | FR-109 | 150 | 154 | completada |
| 160 | [buscar-scrollback-ui](160-buscar-scrollback-ui.md) | FR-109 | 148, 158, 159 | 164 | completada |
| 161 | [tareas-core](161-tareas-core.md) | FR-110 | 148 | 158 | completada |
| 162 | [tareas-ui](162-tareas-ui.md) | FR-110 | 148, 156, 161 | 167 | completada |
| 163 | [plantillas-layout-ui](163-plantillas-layout-ui.md) | FR-111 | 155, 162 | — | completada |
| 164 | [cola-envio-core](164-cola-envio-core.md) | FR-107 | 151 | 160 | completada |
| 165 | [cola-envio-ui](165-cola-envio-ui.md) | FR-107 | 154, 164 | — | completada |
| 166 | [agentes-adaptadores-core](166-agentes-adaptadores-core.md) | FR-108 | 150, 151 | 156 | completada |
| 167 | [agentes-hooks-instalacion](167-agentes-hooks-instalacion.md) | FR-108 | 166 | 162 | completada |
| 168 | [agentes-panel-ui](168-agentes-panel-ui.md) | FR-108 | 154, 165, 166, 167 | 169 | completada |
| 169 | [manual-v1-9-doc](169-manual-v1-9-doc.md) | FR-113 | 148–168 | 168 (solo toca `docs/`) | completada |
| 170 | [cierre-v1-9-nfr](170-cierre-v1-9-nfr.md) | FR-113 | 148–169 | — | completada |

## Continuidad del editor y sesiones con agentes (FR-115…120, arquitectura §19)

| # | Story | Cubre | Depende de | Estado |
|---|---|---|---|---|
| 171 | [editor-al-cerrar-panel-principal](171-editor-al-cerrar-panel-principal.md) | FR-115 · §19.1 | — | completada |
| 172 | [destino-verificado-prompts-tareas](172-destino-verificado-prompts-tareas.md) | FR-117 · §19.3 | 148, 151, 161, 164 | completada |
| 173 | [cierre-multiple-por-proyecto](173-cierre-multiple-por-proyecto.md) | FR-116 · §19.2 | Independiente de 171 | completada |
| 174 | [colas-y-recuperacion](174-colas-y-recuperacion.md) | FR-118, FR-120 · §19.3 | 151, 164 | completada |
| 175 | [historial-codex-y-atribucion](175-historial-codex-y-atribucion.md) | FR-119 · §19.4 | 149, 153, 155 | completada |
| 176 | [diagnostico-version-helper](176-diagnostico-version-helper.md) | FR-119, FR-120 · §19.4 | 149, 166, 167 | completada |
| 177 | [restaurar-conversacion-por-id](177-restaurar-conversacion-por-id.md) | FR-120 · §19.4 | 149, 151, 153 | completada |
| 178 | [comparar-cambios-externos](178-comparar-cambios-externos.md) | FR-120 · §19.4 | 133, 139 | completada |
| 179 | [revision-git-por-proyecto](179-revision-git-por-proyecto.md) | FR-120 · §19.4 | 137, 141 | completada |
| 180 | [siguiente-sesion-con-evento](180-siguiente-sesion-con-evento.md) | FR-120 · §19.4 | 152, 154, 168 | completada |

## Terminal e interfaz (FR-121 a FR-123)

| # | Story | Cubre | Depende de | Paralelo con | Estado |
|---|---|---|---|---|---|
| 181 | [abrir-desde-terminal](181-abrir-desde-terminal.md) | FR-121 | — | [QA 181](../qa/181.md) | completada |
| 182 | [lectura-y-controles](182-lectura-y-controles.md) | FR-122 | — | [QA 182](../qa/182.md) | completada |
| 183 | [pegado-agentes](183-pegado-agentes.md) | FR-123 | 158 | [QA 183](../qa/183.md) | completada |
| 184 | [tierra](184-tierra.md) | FR-124 | 182 | [QA 184](../qa/184.md) | completada |
| 185 | [permiso-codex](185-permiso-codex.md) | FR-108 | — | [QA 185](../qa/185.md) | completada |
| 186 | [fin-turno-codex](186-fin-turno-codex.md) | FR-108 | 185 | [QA 186](../qa/186.md) | completada |
