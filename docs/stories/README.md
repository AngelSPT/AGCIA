# Stories del MVP
Orden = ejecución (A3: workspace → 1 terminal con `claude` → persistencia → pestañas/paneles → helper/árbol → visor). Estado: `pendiente`.

| # | Story | Cubre | Depende de | Estado |
|---|---|---|---|---|
| 01 | [workspace-crates](01-workspace-crates.md) | §6, licencias | — | pendiente |
| 02 | [fase-cero-tmux](02-fase-cero-tmux.md) | FR-1,2,3 | — | pendiente |
| 03 | [ventana-primer-frame](03-ventana-primer-frame.md) | NFR-1,6 | 01 | pendiente |
| 04 | [core-ptyio-conpty](04-core-ptyio-conpty.md) | FR-8 base | 01,02 | pendiente |
| 05 | [terminal-claude-gpui](05-terminal-claude-gpui.md) | FR-7,8, NFR-1,2,3 | 02,03,04 | pendiente |
| 06 | [compat-tui-rendimiento-terminal](06-compat-tui-rendimiento-terminal.md) | FR-8, NFR-5 | 05 | pendiente |
| 07 | [estado-reenganche](07-estado-reenganche.md) | FR-9 parcial | 05 | pendiente |
| 08 | [pestanas-proyecto](08-pestanas-proyecto.md) | FR-4 | 07 | pendiente |
| 09 | [paneles-divisiones](09-paneles-divisiones.md) | FR-7, NFR-4 | 08 | pendiente |
| 10 | [persistencia-layout](10-persistencia-layout.md) | FR-9, NFR-7 | 09 | pendiente |
| 11 | [recuperar-claude-continue](11-recuperar-claude-continue.md) | FR-10 | 10 | pendiente |
| 12 | [helper-listtree-watch](12-helper-listtree-watch.md) | FR-5 base (A1) | 01 | pendiente |
| 13 | [arbol-archivos](13-arbol-archivos.md) | FR-5 | 08,12 | pendiente |
| 14 | [visor-codigo](14-visor-codigo.md) | FR-6 | 10,13 | pendiente |
| 15 | [cierre-mvp-nfr](15-cierre-mvp-nfr.md) | NFR-1..7 | 01–14 | pendiente |
| 16 | [cierre-defectos-qa15](16-cierre-defectos-qa15.md) | defectos QA 15, backlog v1 | 15 | pendiente |

La 12 es independiente y puede adelantarse en paralelo a 03–11.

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
