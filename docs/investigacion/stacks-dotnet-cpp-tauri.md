# Stacks .NET, C++/Qt/Direct* y Tauri: comparativo (18-nov-2026)

Alcance: candidatos 3 (.NET: WinUI 3, WPF, Avalonia), 4 (C++ con Qt 6 o con Direct2D/DirectWrite directo) y 6 (Tauri v2 + xterm.js + CodeMirror 6, como línea base). No se repite lo ya cubierto en `Viabilidad de gestor multiproyecto en Rust.md`. Las secciones "Verificado" llevan enlace a la fuente. Las secciones "Juicio propio" son opinión mía y están marcadas como tal.

## Tabla resumen (1 = peor, 5 = mejor; todo el contenido de las celdas es juicio propio sobre los hechos de abajo)

| Candidato | Rendimiento | Terminal | Windows/WSL | Esfuerzo MVP | Riesgo mant. | Licencia |
|---|---|---|---|---|---|---|
| 3a. WPF + Microsoft.Terminal.Wpf (EasyWindowsTerminalControl) | 4 | 4 | 3 | 4 | 3 | 4 |
| 3b. WinUI 3 + port del TermControl | 4 | 2 | 3 | 2 | 1 | 4 |
| 3c. Avalonia + control de terminal de terceros | 3 | 2 | 3 | 3 | 3 | 4 |
| 4a. C++ / Qt 6 (qtermwidget fork) | 4 | 2 | 2 | 1 | 3 | 2 |
| 4b. C++ directo Direct2D/DirectWrite/D3D | 5 | 1 | 3 | 1 | 2 | 5 |
| 6. Tauri v2 + xterm.js + CM6 | 2 | 3 | 4 | 5 | 3 | 5 |

## 1. Datos verificados con fuente

### Terminal embebible en .NET
- No existe un control WinUI 3 oficial de Microsoft. Hay paquetes de la comunidad: [WindowsTerminal.WinUI3.Control](https://www.nuget.org/packages/WindowsTerminal.WinUI3.Control) (última versión 1.11/1.14 beta, de 2022), y [XamlToolkit.WinUI.Terminal 0.1.0-alpha](https://www.nuget.org/packages/XamlToolkit.WinUI.Terminal/): port WinUI 3 del TermControl basado en Windows Terminal ~1.25, MIT, requiere WinAppSDK >= 1.8, 229 descargas totales, actualizado 2-ago-2026.
- [EasyWindowsTerminalControl](https://github.com/mitchcapper/EasyWindowsTerminalControl) envuelve el backend de Windows Terminal para WPF y WinUI 3. Su propia página llama a la variante WinUI "very alpha and very un-official"; la falta de HwndHost en WinUI 3 obliga a un reemplazo propio. En WPF, otros controles no pueden dibujarse encima del terminal (airspace; solo funcionan los menús contextuales). Tiene 41 estrellas y 30 commits; depende de paquetes beta no oficiales. Paquete en [NuGet](https://www.nuget.org/packages/EasyWindowsTerminalControl) (1.0.38). Su README anuncia render por GPU con el motor de atlas de Windows Terminal.
- Microsoft solo publica el control WPF como muestra ([samples](https://learn.microsoft.com/en-us/windows/terminal/samples)); el ConPTY oficial va en [Microsoft.Windows.Console.ConPTY](https://packages.nuget.org/packages/Microsoft.Windows.Console.ConPTY/) 1.24.
- Avalonia: hay varios controles de terceros jóvenes con ConPTY: [AvaloniaTerminal / SvcSystems.UI.Terminal](https://www.nuget.org/packages/SvcSystems.UI.Terminal), [VirtualTerminal](https://www.nuget.org/packages/VirtualTerminal), [Devolutions.Terminal.Control](https://www.nuget.org/packages/Devolutions.Terminal.Control) (versión 2026.3.4). No encontré datos de calidad, latencia ni conformidad con DEC 2026/Kitty para ninguno.
- No encontré que Files (app) embeba terminal: solo lanza `wt.exe` ([ejemplo](https://gist.github.com/eizedev/f5b940887f981b6b7878267ff5a679c7)).

### Rendimiento de WinUI 3 / .NET
- Native AOT con WinUI 3 es soportado desde Windows App SDK 1.6 ([WindowsReport](https://windowsreport.com/microsoft-unveils-windows-app-sdk-1-6-with-native-aot-support-improved-controls-and-more/)). Microsoft cita -50% de arranque en una app de ejemplo (Contoso Camera) con framework package; una nota de la versión experimental admite código XAML generado no seguro para AOT ([experimental channel](https://learn.microsoft.com/windows/apps/windows-app-sdk/experimental-channel)).
- Un blog midió ventanas vacías en .NET 8: WinUI 3 arranca ~0,5 s más rápido que WPF ([Zenn](https://zenn.dev/suusanex/articles/f642d91df412c9?locale=en)); es un test mínimo. La cifra de 45 MB en reposo del Explorador de archivos (WinUI) viene de prensa ([TweakTown](https://www.tweaktown.com/news/111592/microsoft-is-improving-the-responsiveness-of-windows-11-with-winui-3/index.html)) y mide una app distinta, no una base reproducible.
- Hay quejas de rendimiento WinUI vs WPF en la [discusión #9154](https://www.github.com/microsoft/microsoft-ui-xaml/discussions/9154) y la mejora declarada por Microsoft en [#11096](https://hn.jakechampion.name/reader/https://github.com/microsoft/microsoft-ui-xaml/discussions/11096).

### Latencia de terminales en Windows
- Única medición seria que encontré: [Chad Austin, feb-2024](https://chadaustin.me/2024/02/windows-terminal-latency/), cámara de 240 Hz, mediana. 80x50: conhost/MinTTY (WSL1) 33,3 ms; WezTerm y Alacritty 62-67 ms; Windows Terminal 66,7 ms. Emacs a pantalla completa: conhost 45,8; MinTTY 52; WezTerm 75; Windows Terminal 75; Alacritty 87,5. El autor indica que Windows Terminal 1.19 redujo su latencia a la mitad. No se probó xterm.js/VS Code ni Ghostty. Son datos de 2024, anteriores a lo actual.
- No hay medición publicada de xterm.js frente a terminales nativos: una [discusión de xterm.js](https://github.com/xtermjs/xterm.js/discussions/4318) solo da umbrales de percepción (~20-30 ms) sin medir.

### Tauri / xterm.js / Terax
- Memoria WebView2: Microsoft indica que cada WebView2 crea su propio conjunto de procesos (navegador, renderer, GPU) y que el uso crece con las instancias ([performance](https://learn.microsoft.com/microsoft-edge/webview2/concepts/performance)); sugiere `MemoryUsageTargetLevel=Low` en vistas inactivas. No encontré una medición publicada de un Tauri mínimo en 2026. La medición del informe previo (370 MB Tauri vs 312 MB Electron cargando vscode.dev, [tauri#5889](https://github.com/tauri-apps/tauri/issues/5889)) es de contenido pesado, no de una app ligera.
- Parpadeo de Claude en xterm.js: reportado en [#18084](https://claudeissues.com/issue/18084-severe-screen-flickering-in-vs-code-cursor-integrated-terminal-on-windows) y [#18827](https://claudeissues.com/issue/18827-bug-ui-flickering-in-vs-code-terminal-during-tool-usage-and-general-operation). Claude Code tiene modo `CLAUDE_CODE_NO_FLICKER=1` ([guía](https://dev.to/bean_bean/stop-the-flicker-the-definitive-guide-to-optimizing-claude-code-terminal-ux-32ep)) y el [doc oficial fullscreen](https://code.claude.com/docs/en/fullscreen). Un informe sin verificar atribuye lentitud en VS Code al modo lector de pantalla de xterm.js ([#84712](https://claudeissues.com/issue/84712-bug-fullscreen-full-viewport-repaints-degrade-whole-window-latency-in-the-vs-cod)); aplicaría a VS Code, no necesariamente a una app propia.
- [Terax AI](https://github.com/crynta/Terax-AI): Apache-2.0, ~7-8 MB en disco, sin cifra de RAM publicada, WSL como entorno de primera clase, builds firmadas con SignPath. El README dice que v0.9.0 "está en curso" e incluye pasar de xterm.js a libghostty + WebGPU; el README sigue describiendo xterm.js con WebGL. No hay release 0.9.0 confirmada.

### Qt / C++
- [qtermwidget (LXQt)](https://github.com/lxde/qtermwidget/) declara Qt 6 (qtbase >= 6.6). No documenta Windows. Kate construyó su terminal sobre un fork de qtermwidget con ptyqt y "muchas modificaciones" para Windows/Mac/Linux ([Kate](https://kate-editor.org/post/2023/2023-02-15-kate-win-terminal/)). Las licencias del upstream varían entre fuentes (LGPL-2+ en Debian, GPL-2 en otros índices): hay que revisarlo en el repo.
- Qt: la vía abierta es LGPLv3 con obligaciones (aviso, enlazado dinámico/relink, código fuente), y algunos módulos son solo GPLv3 ([Qt](https://www.qt.io/development/open-source-lgpl-obligations)). [QScintilla](https://riverbankcomputing.com/software/qscintilla) es GPLv3 o comercial: incompatible con distribución cerrada sin comprar licencia.
- AtlasEngine es parte de microsoft/terminal (MIT); el único consumo externo que encontré es vía el control WPF/WinUI del apartado .NET. No verifiqué que exista una librería C++ independiente y estable que lo exponga.

## 2. Juicio propio (no verificado con fuente)

**WPF + Microsoft.Terminal.Wpf.** El mejor camino .NET: el renderer es el AtlasEngine real, así que el "terminal" y el rendimiento de dibujo son los de Windows Terminal (que a su vez se midió ~equivalente a WezTerm en 2024, es decir, no es el más rápido). Problemas: airspace, mantenedor casi único con paquetes beta no oficiales, WPF es una tecnología en mantenimiento, arranque .NET JIT/ReadyToRun por encima de los 300 ms probablemente. Editor: AvalonEdit (MIT) o Scintilla vía Scintilla.NET; Monaco por WebView2 se descarta por RAM. WSL se resuelve igual que en el informe previo (`wsl.exe` + tmux sobre ConPTY); el terminal de Windows Terminal ya soporta DEC 2026, SGR y Kitty parcial, pero no lo verifiqué en el control embebido.

**WinUI 3.** Peor para este caso: sin terminal fiable (alpha con 229 descargas), WinUI 3 con quejas de rendimiento y Native AOT todavía con aristas. Solo tendría sentido si Microsoft publica el TermControl oficial; no lo hay a noviembre de 2026.

**Avalonia.** Multiplataforma y buen render (Skia), pero el control de terminal sería de terceros inmaduro; el esfuerzo sería escribir/pulir ese widget. No lo recomiendo salvo que se quiera Linux nativo.

**Qt 6.** Excelente rendimiento y arranque, pero hay que mantener un fork de qtermwidget en Windows, C++ en solitario, y la licencia empuja a LGPL con enlace dinámico (uso personal: sin problema práctico) y QScintilla en GPL. Esfuerzo alto sin ventaja clara sobre Rust/GPUI.

**C++ directo sobre D2D/DWrite/D3D.** El mejor techo teórico de latencia, pero hay que escribir el emulador completo (o integrar libvterm/libghostty), IME, selección, UI y paneles. Es la opción de más esfuerzo; no recomendable para un dev en solitario con un MVP corto.

**Tauri + xterm.js + CM6.** Menor esfuerzo y funcionalidad más completa (xterm 6 soporta DEC 2026 según el informe previo), pero no cumple los objetivos de RAM (<150 MB con 10 terminales) con alta probabilidad y la latencia de xterm.js es probablemente peor que la de un renderer nativo (sin medición que lo confirme). Como línea base de MVP sigue siendo la más rápida de llegar.

## 3. Lo que NO pude verificar
- RAM y tiempo de arranque reales de un hola-mundo WinUI 3 (con/sin Native AOT), WPF, Avalonia y Tauri/WebView2 en este hardware: no hay medición publicada comparable; hay que medir.
- Latencia tecla-pixel de xterm.js (WebGL) frente a Windows Terminal/WezTerm/Alacritty/Ghostty en Windows, y de VS Code terminal: no existe medición pública que encontrara. Tampoco hay datos de Ghostty en Windows.
- Si el control embebido de Windows Terminal (WPF/WinUI) soporta DEC 2026, protocolo Kitty y IME de forma completa.
- Estado real de qtermwidget en Windows más allá del fork de Kate; Konsole parts en Windows.
- Si v0.9.0 de Terax (libghostty/WebGPU) existe y qué RAM consume.
- Reutilización independiente de AtlasEngine fuera del control de Windows Terminal.

## 4. Ranking dentro de este grupo (juicio propio)
1. **Tauri v2 + xterm.js + CM6**: la más rápida de entregar y con el mejor ajuste a WSL; su debilidad es la RAM/latencia frente a los objetivos. Medir pronto.
2. **WPF + Microsoft.Terminal.Wpf (EasyWindowsTerminalControl)**: única ruta con un renderer nativo de Windows Terminal ya hecho; riesgo por mantenedor único y airspace.
3. **Avalonia + terminal de terceros**: sensato si se valora Linux, pero con widget inmaduro.
4. **WinUI 3**: sin terminal fiable ni ventaja medida.
5. **Qt 6**: viable, pero fork de qtermwidget, esfuerzo y licencia GPL en el editor.
6. **C++ directo (D2D/DWrite)**: máximo rendimiento teórico, esfuerzo inabordable para un dev en solitario.
