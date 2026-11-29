# Análisis de mejoras tras v1.5 (2026-11-29)

Entrada del ciclo BMAD para las features v1.6–v1.9. Evidencia `archivo:línea` sobre master 65bf709.
Alcance aprobado por el usuario (2026-11-29, literal): «Vamos a atender todos los puntos de rendimiento, Atiende todos los elementos de robustez, Sobre las funcionalidades añade todo lo de Editor, de panel de sesiones todo menos integracion agf, añade todo de terminal y proyecto, calidad de vida añade todo menos añadir papelera en wsl, de UX/UI añade todos y añade tambien un interpretador de MD que haga que el manual de usuario no se vea como un md plano sino un md interpretado bien bonito estilizado al tema de AGCIA, añade tambien un sistema de temas, de momento tendremos 3, oscuro (el normal), claro y VS CODE (el azul de vs code), y de salud del proyecto atiende todo».

## Ya resuelto (no reabrir)
Damage tracking + `RowCache` en el terminal (`agm-ui/src/term_view.rs:2741-2775`); lecturas PTY 64 KiB y wakeups coalescidos (`session.rs:75`); editor con `ropey` y resaltado incremental con checkpoints cada 64 líneas (`agm-core/src/viewer.rs:279-360`); `WrapMap::update_line`; SyntaxSet perezoso tras el primer frame (`tabs.rs:387`); 0 wakeups en reposo.

## A. Rendimiento (todo dentro)
- P1 `open_folder` llama a `cfg.check` (→ `wsl.exe test -d`, `conpty.rs:148`) y `cfg.live` (→ `wsl.exe tmux list-sessions`, `agm-app/src/main.rs:129,482`) en serie en el hilo de UI (`agm-ui/src/tabs.rs:1342,1348`). Con `--open`, `resolve_launch` hace list_live + N×check_dir antes de la ventana (`main.rs:187-191`). → asíncrono con estado «abriendo…», una sola llamada.
- P2 Árbol WSL relista la raíz entera tras cada evento (`agm-core/src/tree.rs:1060-1071`); la ruta local ya empalma con `splice_dir` (`tree.rs:954`). Snapshots clonados dos veces (`tree.rs:962,1111`); `TreeModel::rebuild` hace `join("/")` y `clone` por fila (`tree.rs:163-183`). → listado por subcarpeta + empalme, `Arc` compartido.
- P3 Pintado del terminal: `font_base.clone()`, `r.text.clone().into()` y `shape_line` por cada tramo de cada fila en cada frame aunque la fila esté limpia (`term_view.rs:2804-2825`). → guardar la línea formada en `RowData`.
- P4 `build_row` cuadrático: `r.col + r.text.chars().count() == col` por celda (`term_view.rs:2973`). → `end_col` en `Run`.
- P5 Perfil release sin `lto`/`codegen-units` (`Cargo.toml:25-27`). → `lto="thin"`, `codegen-units=1`, PDB separado; NO `panic="abort"` (catch_unwind en treeops.rs:1025, imgview.rs:367, input_gate.rs:177, fsops/queue.rs:39). Opcional `[profile.dev.package."*"] opt-level=2`.
- P6 Barra del terminal parpadea con salida continua: +7,5 pt CPU con 6 terminales (D1 v1.3, `docs/v1-3-resultados.md`).
- P7 NFR-7 2,3 s (objetivo <2 s): `ensure_started` arranca todos los paneles de todas las pestañas a la vez (`tabs.rs:807-824`). → pestaña activa primero, resto escalonado/pool.
- P8 (sospecha) alacritty con historial por defecto 10 000 líneas (`term.rs:105`) inútil bajo tmux → `scrolling_history=0` con tmux.
- P9 (sospecha) contención del `std::Mutex` de `TermState` entre lector (advance de 64 KiB) y paint → medir; FairMutex o lecturas troceadas.
- P10 Menores: `Document::line` asigna dos veces (`editor.rs:333`); `undo.remove(0)` → `VecDeque` (`editor.rs:396`); Enter con wrap reconstruye todo el WrapMap (`edit.rs:381-383`).
- P11 Deuda de medición abierta: D1 v1.5 NFR-2 +0,24 ms (bisecar 80–82); E3/E4 v1.4 (parón 93 ms al mover 2 000 en Windows; papelera 2 000 sin medir); D3 v1.3 RAM retenida por D3D11 tras cerrar imagen; NFR-4 ~197 MB Marginal.

## B. Robustez (todo dentro)
- R1 Handshake del helper sin timeout y bajo `conns.lock()` global (`tree.rs:351-357`, `helper_client.rs:55-62`): un WSL colgado bloquea árbol, panel y scroll de todas las pestañas. → handshake fuera del lock + timeout.
- R2 Sin `panic::set_hook` (0 en el repo) y 281 `lock().unwrap()` (80 en term_view.rs): un pánico envenena mutex y tumba la UI sin rastro. → hook a log + `parking_lot` o `unwrap_or_else(into_inner)`.
- R3 `ConPty::write` bloqueante (riesgo residual story 52, hip. 5).
- R4 Modo copia de tmux tras rueda/barra deja la terminal sin poder escribir hasta Esc/Ctrl+Shift+R → salir del modo copia al teclear.
- R5 Backlog QA 05-16 sin verificar: OSC 52 sin tope, `to_wsl` ignora la distro, `save_now` síncrono, `remember_detached` solo en memoria, test `dead_pane` intermitente.
- R6 Clic en toast sin verificar; plan B `agcia://` (A12) no implementado (`agm-ui/src/toast.rs:6-8`).
- R7 `tabs.rs:2976-2978` patrón `is_some()+unwrap()`.

## C. Funcionalidades
**Editor (todo):** buscar/reemplazar en archivo (Ctrl+F/Ctrl+H), ir a línea (Ctrl+G), búsqueda global en el proyecto (ripgrep vía helper; hoy `Ctrl+Shift+F` = mostrar/ocultar árbol → reasignar), varios archivos abiertos + historial atrás/adelante + reabrir cerrado, diff de git del archivo + marcas en el margen, vista previa de Markdown, autoindentado, comentar línea, duplicar/mover línea, multicursor, cierre de paréntesis, barra horizontal sin ajuste (S142), no perder deshacer tras recarga externa.
**Panel de sesiones (todo menos AGF):** tokens/contexto por sesión en vivo (FR-14), historial de sesiones y reanudar una concreta (`claude --resume <id>`; hoy solo `--continue`, `panel_view.rs:413`, `panes.rs:189`), plantillas de prompt, enviar un prompt a varias sesiones, cola de tareas, Codex/Gemini en panel y hooks (hoy solo en la vista de uso, `usage_view/charts.rs:20-25`).
**Terminal y proyecto (todo):** buscar en el historial del terminal, tareas por proyecto (p. ej. `pnpm dev` con atajo), plantillas de layout por proyecto, confirmación al pegar varias líneas, no pegar con Ctrl+V dentro de vim/nano (`#{alternate_on}`), rutas soltadas relativas al cwd (no a la raíz).
**Fuera (decisión del usuario):** integración AGF activa (ver/lanzar stories); papelera en WSL.

## D. Calidad de vida (todo menos papelera WSL)
Helper autoinstalable (embebido; «Actualizar helper»/«Instalar hooks» en un clic; hoy `scripts/install-helper.sh` manual, pedido en las 6 versiones); UI de ajustes (hoy `config.toml` con 6 campos, `agm-core/src/state.rs:190-204,302-304`, inválido se ignora sin avisar); zoom de fuente Ctrl +/− en terminal y editor (hoy 13 px fijos, `term_view.rs:37`); paleta completa generada del registro `agm-core::shortcuts` (hoy 6 comandos, `agm-core/src/file_menu.rs:141-178`) y sin tener que escribir `>`; menú de diagnóstico (abrir log `%LOCALAPPDATA%\agm\logs\agm.log`, copiar versiones app/helper/tmux/distro); clic en notificación que enfoca la sesión + «no molestar»; árbol: filtro al escribir, ocultar ignorados, patrones ocultos.

## E. UX/UI (todo)
Atajos: pares duplicados `Ctrl+Shift+D`=`B`, `Ctrl+Shift+E`=`N`; `Alt+Z` capturado por el overlay NVIDIA; `Ctrl+Alt+U` falla con AltGr; `F1` se consume siempre; `Ctrl+Shift+F` no busca; `Ctrl+1..9` para cambiar de proyecto; reasignar atajos. Pestañas: renombrar y color por proyecto; terminales renombrables y renumerables («bash 1 | bash 3»). Manual: dice `layout.json` donde el código usa `state.json`; falta sección de configuración.
**Añadidos por el usuario:** (1) intérprete de Markdown que renderice el manual de usuario con estilo AGCIA (encabezados, tablas alineadas, código, listas, enlaces), no texto plano; reutilizable para la vista previa de Markdown del editor. (2) Sistema de temas con 3 temas: Oscuro (el actual, por defecto), Claro y «VS Code» (azul de VS Code); seleccionable en ajustes/paleta, persistido, todos con contraste comprobado (agm-theme ya tiene `contrast.rs` y `no_literals`; hoy un único `&'static Theme` `dark()`, `agm-theme/src/lib.rs:5`).

## F. Salud del proyecto (todo)
- `scripts/check.sh` no ejecuta tests de agm-ui/agm-app (24 archivos con `#[test]`), ni `cargo clippy -D warnings` (falla hoy en agm-core ejemplo `remote`, E4 v1.5), ni `cargo fmt --check`, ni build `--release`; sin `[workspace.lints]`.
- Dividir `agm-ui/src/tabs.rs` (3935 líneas; bloques: arranque/persistencia 290-560, uso/manual 560-807, ensure_started/árbol/editor 807-1110, enlaces/paleta/abrir 1110-1420, cerrar/recuperar 1420-1730, divisiones/paneles 1728-2105, guion test 2114-2430, on_key 2436-2687, render 2688-3157, restart/confirmación 3158-3322, menús 3323-3869) y `term_view.rs` (paint 2692-3035, bench 2060-2230, input).
- Código de bench en el binario de release sin `cfg` (`term_view.rs:2060-2230`; `paint` toma locks de `tput`/`probe` en cada frame, 2711 y 2786).
- Residuos: 125 worktrees en `.claude/worktrees` (4,6 GB) y ~179 ramas ya fusionadas; carpeta vacía literal `C:\Users\angel\dev\agm-qa03` en la raíz; rama `worktree-agent-a95c06b0145341451` (duplicado de 5350684). La limpieza masiva necesita permiso explícito del usuario (bloqueada por el clasificador 2026-11-29).
- Checklist manual único y vivo (DPI ≠100 %, arranque en frío, clic en toast, OLE, teclado físico) en lugar de repetirlo por versión; tablas de estado de `docs/stories/README.md` desactualizadas (dicen «pendiente» para stories entregadas).
- Las mediciones de cierre usaron el helper instalado antiguo (B3): el cierre debe reinstalar antes de medir.
