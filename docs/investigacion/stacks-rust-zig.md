# Stacks nativos en Rust y Zig para el gestor multiproyecto

Fecha: 18-nov-2026. Autor: persona Analista (BMAD). Alcance: candidatos 1, 2 y 5 del encargo más WezTerm, Rio y portable-pty/ConPTY. Complementa `Viabilidad de gestor multiproyecto en Rust.md` (no se repite lo ya dicho allí: Tauri/xterm.js, ConPTY, ayudante WSL, hooks).

Convención: **[V]** = verificado con fuente enlazada; **[J]** = juicio propio. Puntuaciones 1–5, donde 5 es lo mejor (en "Esfuerzo MVP" 5 = poco esfuerzo; en "Riesgo" 5 = poco riesgo; en "Licencia" 5 = permisiva y reutilizable).

## 1. Tabla resumen

| Candidato | Rendimiento | Terminal | Windows/WSL | Esfuerzo MVP | Riesgo | Licencia |
|---|---|---|---|---|---|---|
| A. GPUI + `alacritty_terminal` (+ gpui-component) | 5 | 4 | 4 | 3 | 2 | 4 |
| B. iced + `iced_term` | 3 | 3 | 3 | 3 | 3 | 5 |
| C. egui + `egui_term` | 3 | 2 | 3 | 3 | 3 | 5 |
| D. Slint / Makepad / Floem / Xilem | 4 | 1 | 2 | 1 | 2 | 4 |
| E. Zig: libghostty-vt + UI propia | 4 | 3 | 2 | 1 | 2 | 5 |
| F. Reutilizar WezTerm (`wezterm-term`) | 3 | 4 | 4 | 2 | 3 | 5 |
| G. Reutilizar Rio (sugarloaf + teletypewriter) | 4 | 3 | 3 | 2 | 3 | 5 |

Los números son [J], construidos con los hechos de las secciones siguientes.

## 2. Candidato A: GPUI + alacritty_terminal

**Hechos [V]**
- `gpui` está en crates.io (0.2.2, Apache-2.0, 517 k descargas, crate tocado el 2026-10-30) ([crates.io/gpui](https://crates.io/crates/gpui)), pero su código vive en el monorepo de Zed ([Cargo.toml de gpui](https://raw.githubusercontent.com/zed-industries/zed/main/crates/gpui/Cargo.toml)). Zed publicó la 1.28.1 el 2026-11-11 ([releases](https://github.com/zed-industries/zed/releases)).
- En la práctica los proyectos usan instantáneas **`gpui-pre` fijadas con versión exacta** (`=0.3.12`), porque "cualquier instantánea puede cambiar la API de GPUI" y una dependencia con caret ya rompió a usuarios (#3156) ([Cargo.toml de gpui-component](https://raw.githubusercontent.com/longbridge/gpui-component/main/Cargo.toml)). Es decir: la API sigue inestable y la gestiona un tercero (Longbridge).
- `gpui-component`/`gpui-kit` 0.10.0 (2026-11-16, Apache-2.0, ~21 k estrellas): dock con pestañas arrastrables, divisiones anidadas y layout serializable; editor con Tree-sitter y LSP "estable a 200 k líneas"; Windows soportado ([repo](https://github.com/longbridge/gpui-component), [crates.io](https://crates.io/crates/gpui-component)). **Su README no menciona terminal** (búsqueda del repo sin resultados de "terminal").
- El terminal de Zed (`crates/terminal`, `crates/terminal_view`) es **GPL-3.0-or-later** y depende de `alacritty_terminal` ([terminal/Cargo.toml](https://raw.githubusercontent.com/zed-industries/zed/main/crates/terminal/Cargo.toml), [terminal_view/Cargo.toml](https://raw.githubusercontent.com/zed-industries/zed/main/crates/terminal_view/Cargo.toml)). No es reutilizable en un producto permisivo; sí como referencia de arquitectura. `alacritty_terminal` 0.26.0 (2026-04-06) es Apache-2.0 ([crates.io](https://crates.io/crates/alacritty_terminal)).
- Ya existe un ecosistema GPUI + alacritty_terminal en Windows, de licencia permisiva y muy cercano a lo pedido:
  - **tty7** (Apache-2.0, 1,5 k estrellas, release v26.10.0): terminal con pestañas/splits, IME, WSL, servidor persistente que sobrevive a la ventana. Sus propios benchmarks (macOS M1 Pro, 5 ejecuciones): `cat` de 11 MB 95 ms vs 239 ms Alacritty; memoria en frío 116 MB (GUI 105 + servidor 11) ([README](https://github.com/l0ng-ai/tty7)). Son cifras del autor, solo macOS.
  - **Runner** (MIT desde 2026-09-22; antes GPL-3.0 durante un mes; v0.20.1 del 2026-11-18): agentes (Claude Code, Codex…) cada uno con su TUI real en rejilla `alacritty_terminal`, ratón, IME, árbol/lector de ficheros, splits; **empaqueta `conpty.dll` + `OpenConsole.exe`**; cita el terminal de Zed como referencia ([README](https://github.com/yicheng47/runner)).
  - **Sheprd** (Apache-2.0, Windows/macOS/Linux; árbol de worktrees, estado de agentes, review de diffs) ([README](https://github.com/sheprd-labs/sheprd)); **termy** (MIT, instalador Windows) ([README](https://github.com/lassejlv/termy)); **OxideTerm** (GPL-3.0; declara 23,5 MB en reposo en Windows, frente a 182 MB de su versión Tauri) ([README](https://github.com/AnalyseDeCircuit/oxideterm)); crate `gpui-terminal` 0.1.0 (Apache-2.0, 50 estrellas, último push 2026-07) ([repo](https://github.com/zortax/gpui-terminal)).
- Rendimiento de Zed: la cifra pública es de proveedor ("<10 ms de tecleo", ~600 MB RAM) ([zed.dev/compare/vscode](https://zed.dev/compare/vscode)); los blogs que lo comparan con VS Code dan rangos incoherentes (2 vs 12 ms; 142 vs 730 MB) y sin metodología, así que **no los uso**.
- En Windows, la latencia tecla→píxel medida con cámara de 240 Hz (2024) fue 33–87 ms según terminal; Alacritty+WSL1 62,5 ms, Windows Terminal 66,7 ms, y la de conhost/MinTTY la menor ([Chad Austin](https://chadaustin.me/2024/02/windows-terminal-latency/)). Windows Terminal 1.19 la habría reducido a la mitad. Esto sugiere que el objetivo "<10 ms" es difícil de cumplir en Windows con ConPTY y composición DWM, sea cual sea el framework **[J]**.

**Juicio [J]**: es el único stack con árbol+dock+editor listos y con tres proyectos reales que ya resuelven el terminal (el hueco que dejaba el informe anterior). Reduce el MVP estimado antes (2–4 meses) a quizá 6–10 semanas si se parte de tty7/Runner/Sheprd como referencia o base (licencias permisivas; revisar que Runner cambió de GPL a MIT). Riesgo principal: la API de gpui cambia y dependes de `gpui-pre` de un tercero; mitigación: fijar versión exacta y no actualizar salvo necesidad. Protocolos (DEC 2026, Shift+Enter, etc.) dependen de `alacritty_terminal` y de la capa de teclas propia: ver "No verificado".

## 3. Candidatos B y C: iced y egui

**Hechos [V]**
- `iced_term` 0.8.0 (2026-03-27; 27 k descargas): widget sobre `alacritty_terminal`; su README avisa de "API inestable" y de que "no provee todas las funciones de terminal"; lista PTY, color, ratón por modos, selección, scroll, hipervínculos ([README](https://github.com/Harzu/iced_term), [crates.io](https://crates.io/crates/iced_term)). `iced` 0.14.0 (2025-12-07) sigue pre-1.0 ([crates.io](https://crates.io/crates/iced)).
- `egui_term` 0.1.0 (2025-04-24; 4,5 k descargas): mismo autor y misma advertencia; sin versión nueva en 18 meses ([crates.io](https://crates.io/crates/egui_term)). `egui` 0.37.0 (2026-10-15) ([crates.io](https://crates.io/crates/egui)).

**Juicio [J]**: ambos usan wgpu y funcionan en Windows, pero faltan árbol, dock y editor de calidad (iced/egui tienen docks de comunidad, no verificados). egui es modo inmediato: repinta toda la UI y gasta CPU/energía de más. Para un TUI exigente como Claude haría falta fork/ampliación del widget (IME, DEC 2026, teclado). Mantenimiento: un autor. iced es el plan B razonable si GPUI se vuelve inmanejable; egui lo descartaría.

## 4. Candidato D: Slint, Makepad, Floem, Xilem

**Hechos [V]**: Slint 1.19.0 (2026-11-16) está activo ([crates.io](https://crates.io/crates/slint)); Makepad 1.0.0 (2025-05-13) ([crates.io](https://crates.io/crates/makepad-widgets)); Floem 0.2.0 (2024-11-14, sin release en 12 meses) ([crates.io](https://crates.io/crates/floem)); Xilem 0.4.0 (2025-10-29) ([crates.io](https://crates.io/crates/xilem)). Búsquedas en crates.io y GitHub de "terminal" para cada uno no devolvieron ningún widget de terminal utilizable (solo proyectos sin estrellas).

**Juicio [J]**: tendrías que escribir el emulador visual desde cero (glifos, selección, IME, teclado) además del resto. Floem parece abandonado. Descartados para este proyecto; "ausencia de widget" es un hallazgo de búsqueda, no una prueba de que no exista nada.

## 5. Candidato E: Zig/Ghostty y libghostty

**Hechos [V]**
- Ghostty (MIT, 64 k estrellas) distribuye apps nativas solo para macOS (Metal) y Linux (GTK/OpenGL); su `src/apprt` no contiene runtime Windows; el PR "Native Win32 App Runtime" (#1519) figura cerrado ([README](https://github.com/ghostty-org/ghostty), [apprt](https://github.com/ghostty-org/ghostty/tree/main/src/apprt), [PR 1519](https://github.com/ghostty-org/ghostty/pull/1519)). No hay app Windows oficial.
- `libghostty-vt` (parser + estado de terminal, MIT) se declara compatible con macOS, Linux, **Windows** y WASM; "las firmas de la API siguen en flux" ([README](https://github.com/ghostty-org/ghostty)). Mitchell Hashimoto lo describe como parser/estado **sin renderizado**; el render GPU (OpenGL/Metal) y el manejo de entrada son bibliotecas futuras ([libghostty is coming](https://mitchellh.com/writing/libghostty-is-coming)). Existe el binding Rust `libghostty-vt` 0.2.2 (2026-09-28, 210 k descargas) ([crates.io](https://crates.io/crates/libghostty-vt)).
- Forks Windows comunitarios: winghostty/noctty (un mantenedor; OpenGL por defecto, D3D11 en beta; ConPTY; WSL desde menú; no es librería) ([status](https://raw.githubusercontent.com/amanthanvi/winghostty/main/docs/status.md)); "Phantty" en Zig sobre libghostty-vt (autodeclarado, sin verificar).

**Juicio [J]**: no hay UI nativa Zig/Odin comparable a árbol+dock+editor; habría que hacerlo todo (o incrustar el VT en una UI Rust/GPUI, que es la variante realista: GPUI + `libghostty-vt` como motor en lugar de alacritty_terminal). Esfuerzo muy alto en solitario; riesgo de API inestable + Windows poco rodado. Interesante como futuro sustituto del emulador dentro de A, no como stack propio.

## 6. WezTerm, Rio, portable-pty

**Hechos [V]**
- WezTerm: licencia MIT ([LICENSE.md](https://raw.githubusercontent.com/wezterm/wezterm/main/LICENSE.md)); 29,6 k estrellas; último release estable **2024-02-03**, aunque hay commits y nightlies en nov-2026 ([releases](https://github.com/wezterm/wezterm/releases)); 1.558 issues abiertos; el propio mantenedor lo llama proyecto de ratos libres ([README](https://github.com/wezterm/wezterm)). `wezterm-term` (MIT, "núcleo VT… útil para implementar emuladores") **no está publicado en crates.io**: solo como dependencia git ([term/Cargo.toml](https://raw.githubusercontent.com/wezterm/wezterm/main/term/Cargo.toml), consulta a crates.io: "does not exist"). Issue abierto con TUIs tipo Ink (DECSTBM `ESC[;r`), relevante para Claude ([#8353](https://github.com/wezterm/wezterm/issues/8353)).
- `portable-pty` 0.9.0 (**2025-02-11**, 30 M descargas) ([crates.io](https://crates.io/crates/portable-pty)); `termwiz` 0.23.3 (2025-03) ([crates.io](https://crates.io/crates/termwiz)): estables pero sin actividad de publicación en 20 meses.
- Rio (MIT, 7,7 k estrellas): v0.5.32 del 2026-11-15; publica MSI e instalador portable para Windows x64/ARM64 ([release](https://github.com/raphamorim/rio/releases/tag/v0.5.32)); crates `sugarloaf` (render) y `teletypewriter` 2.0.1 (PTY) publicados ([crates.io](https://crates.io/crates/sugarloaf), [crates.io](https://crates.io/crates/teletypewriter)). No encontré benchmarks propios.

**Juicio [J]**: `wezterm-term` es un buen emulador (sin render), pero la dependencia git y el ritmo de WezTerm son un riesgo; `portable-pty` es la opción más probada para ConPTY desde Rust, aunque tty7 y Runner parecen llevar su propia capa (no lo verifiqué). Rio es sobre todo una app: reutilizar `sugarloaf` implica construir tú la UI alrededor y aprender un render ajeno.

## 7. No pude verificar

- Cifras propias de RAM (10 terminales), arranque en frío y latencia tecla→píxel de **cualquier** candidato en Windows 11; todas las cifras de tty7/OxideTerm/Zed son autodeclaradas y de macOS (excepto la RAM en reposo de OxideTerm en Windows).
- Si `alacritty_terminal` 0.26 soporta salida sincronizada DEC 2026, foco y teclado Kitty, y cómo lo exponen tty7/Runner/`gpui-terminal`; si el IME de GPUI funciona bien en Windows con CJK/tildes.
- Qué crate PTY usan tty7/Runner en Windows y su comportamiento con `wsl.exe`.
- Estabilidad real de `gpui-pre` entre versiones; calidad de docks de iced/egui; estado del "Phantty"; ausencia de terminal en Slint/Makepad/Floem/Xilem (solo búsqueda de crates/GitHub).
- Licencia exacta de las partes de Zed distintas de terminal (el repo es mixto: GitHub marca NOASSERTION).

## 8. Ranking dentro de este grupo

1. **A. GPUI + `alacritty_terminal`** (tomando como referencia/base tty7, Runner o Sheprd, de licencia permisiva; no copiar `crates/terminal` de Zed por ser GPL). Única opción con terminal, dock, editor y casos reales en Windows.
2. **B. iced + `iced_term`** (plan B; widget inmaduro).
3. **F/G. WezTerm (`wezterm-term` vía git) o Rio** como componentes de emulador/render, no como stack.
4. **C. egui + `egui_term`**.
5. **E. Zig/libghostty-vt**: mirarlo como motor VT futuro dentro de A.
6. **D. Slint / Makepad / Floem / Xilem**.

Nota de cierre [J]: ningún stack nativo evita el techo de latencia de ConPTY en Windows; el informe previo ya propone mover las PTY al ayudante WSL, que es independiente del framework y encaja con el diseño de servidor persistente de tty7.
