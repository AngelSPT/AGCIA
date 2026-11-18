# Brief: gestor multiproyecto para Claude Code (Windows 11 + WSL2)

Fecha: 2026-11-18. Autor: Analista (BMAD). Fuentes: `PROMPT-INICIAL.md`, `docs/investigacion/stacks-rust-zig.md` (**[RZ]**), `docs/investigacion/stacks-dotnet-cpp-tauri.md` (**[DN]**), `docs/investigacion/Viabilidad de gestor multiproyecto en Rust.md` (**[VB]**, leído en diagonal). En [RZ]/[DN] las cifras marcadas "verificado" tienen enlace; las puntuaciones son juicio. **Ninguna cifra de RAM, arranque o latencia de ningún candidato está medida en este PC**: de ahí el spike.

## 1. Problema y usuario

Un único usuario (desarrollador en solitario, Windows 11 + WSL2 Ubuntu) trabaja a diario con 6–10 proyectos (Odoo, webs, agentes) y hoy abre **una ventana de VS Code por proyecto** solo para tener árbol de archivos y varios terminales con `claude`. Coste: mucha RAM, escritorio desordenado y ninguna vista de "qué proyecto necesita mi atención". Se busca una app de escritorio propia con pestañas por proyecto, árbol + visor/edición ligera, varios terminales (TUI de Claude sin artefactos), persistencia total (las sesiones siguen vivas), panel global alimentado por hooks oficiales y convivencia con `agf`/tmux. No es un IDE. Zed ya abre varios proyectos en una ventana pero sin pestañas reales ni panel de sesiones de Claude [VB].

## 2. Objetivos de rendimiento (criterio que manda)

Se exige app nativa; Tauri solo si se demuestra que la nativa no es viable. Objetivos del prompt, con mi ajuste:

| Métrica | Objetivo del prompt | Ajuste propuesto |
|---|---|---|
| Arranque en frío | < 300 ms | Mantener (hasta primer frame útil de la ventana) |
| Latencia tecla→píxel | < 10 ms | **Dividir**: <10 ms en la parte de la app (evento de tecla → pintado del eco); recorrido completo con eco de la PTY (medido internamente) ≤ 30 ms pasa, ≤ 50 ms marginal. Ver discrepancia 1 |
| RAM, 10 terminales | < 150 MB | Mantener, sumando **todo el árbol de procesos** (incl. `msedgewebview2`); la RAM de WSL (tmux/claude) es igual en todos y se mide aparte |
| Scroll de salida masiva | 60+ fps | Mantener; además rendimiento de `cat` en MB/s frente a Windows Terminal en el mismo PC |
| CPU en reposo (nuevo) | no definido | < 1 % con 6 sesiones `claude` inactivas |

## 3. Comparativo consolidado (1 = peor, 5 = mejor; Esfuerzo 5 = poco esfuerzo; Riesgo 5 = poco riesgo; Licencia 5 = permisiva)

| Grupo | Rend. | Term. | Win/WSL | Esf. MVP | Riesgo | Lic. | Motivo (fuente) |
|---|---|---|---|---|---|---|---|
| 1. Rust + GPUI + `alacritty_terminal` | 5 | 4 | 4 | 3 | 2 | 4 | Único con dock+editor (gpui-component) y tres referencias permisivas en Windows con Claude/WSL (tty7 Apache, Runner MIT, termy MIT); API inestable (`gpui-pre` fijado), terminal de Zed es GPL [RZ §2] |
| 2. Rust + iced/egui/Slint/Makepad/Floem/Xilem | 3 | 2 | 3 | 2 | 3 | 4 | Solo `iced_term`/`egui_term` existen, inmaduros y de un autor; el resto sin widget de terminal; iced = plan B dentro de Rust [RZ §3-4]. Media del grupo (iced 3/3/3/3/3/5; Slint-Makepad 4/1/2/1/2/4) |
| 3. .NET (WPF + Microsoft.Terminal.Wpf; WinUI 3; Avalonia) | 4 | 4 | 3 | 4 | 3 | 4 | Mejor opción WPF: renderer real de Windows Terminal, pero mantenedor único, paquetes beta y *airspace*; WinUI 3 sin terminal fiable (alpha, 229 descargas) [DN §1-2] |
| 4. C++ (Qt 6 / Direct2D directo) | 4 | 2 | 2 | 1 | 3 | 3 | Qt: fork de qtermwidget en Windows y QScintilla GPL; D2D: techo teórico máximo pero emulador completo desde cero [DN §2]. Licencia: Qt 2, D2D 5 |
| 5. Zig/Odin (Ghostty/libghostty) | 4 | 3 | 2 | 1 | 2 | 5 | Ghostty sin app Windows oficial; `libghostty-vt` (solo parser/estado, API "en flux") sirve como motor futuro dentro del grupo 1, no como stack [RZ §5] |
| 6. Tauri v2 + xterm.js (WebGL) + CM6 | 2 | 3 | 4 | 5 | 3 | 5 | Más rápido de entregar y xterm 6 con DEC 2026 [VB]; WebView2 = Chromium con procesos propios, 100–400 MB estimados [VB, DN]; parpadeo de Claude en xterm.js reportado (#18084) |

Nota: el Rendimiento de los grupos 1, 3, 4 y 5 es teórico; el único dato Windows publicado (Chad Austin, 2024, cámara 240 Hz) da 33–87 ms según terminal, con conhost/MinTTY el más bajo y Windows Terminal/WezTerm/Alacritty en 62–87 ms [RZ §2, DN §1].

## 4. Recomendación razonada

1. **Destino: Rust + GPUI + `alacritty_terminal` con núcleo sin UI** (PTY manager, estado, persistencia, bus de eventos) y ayudante Linux en WSL. Es el único grupo que satisface a la vez "nativo/GPU" y "esfuerzo abordable en solitario": el hueco que antes impedía a GPUI (terminal) ya lo cubren proyectos reales de licencia permisiva [RZ]. El núcleo sin UI limita el riesgo de API inestable de GPUI y permite cambiar de piel (iced) o de motor VT (libghostty-vt) sin rehacer lo demás.
2. **Línea base: Tauri v2 + xterm.js**: no como destino (RAM casi seguro fuera de objetivo) sino como control y como seguro de entrega si GPUI falla.
3. **Plan B nativo: WPF + Microsoft.Terminal.Wpf**, solo si GPUI falla (ver discrepancia 2).
4. **Descartados**: WinUI 3, Qt, C++ directo, Zig/Odin como stack propio, egui, Slint/Makepad/Floem/Xilem.
5. **Arquitectura transversal**: la hipótesis de que ConPTY impone un suelo de latencia afecta a cualquier stack, así que el spike mide también la ruta sin ConPTY.

## 5. Finalistas y definición del spike

**Finalistas**: (F1) Rust+GPUI+alacritty_terminal; (F2) Tauri v2+xterm.js WebGL (línea base). Control externo: Windows Terminal en el mismo PC y los mismos tests. Reserva sin construir: WPF.

**Dos rutas de PTY hacia WSL**, probadas con F1 (y la (a) también con F2):
- (a) ConPTY (par `conpty.dll`+`OpenConsole.exe` empaquetado) + `wsl.exe -d Ubuntu --cd <ruta> -- tmux -L agm new -A -s <p>-<n>`.
- (b) Ayudante Linux en WSL que posee PTYs nativas (tmux attach en una PTY Linux) y transmite bytes por stdio de `wsl.exe` lanzado con pipes (sin ConPTY).

**Escenario**: una ventana con 6 terminales WSL ejecutando `claude` (+ ampliación a 10 para RAM) y un árbol de archivos sobre un repo de ~20 k ficheros; `.gitignore` respetado.

**Método de medición (Windows 11, PC real, build release, 10 repeticiones salvo indicación, informar p50/p95)**

| Métrica | Herramienta y método |
|---|---|
| Arranque en frío | Tiempo desde `CreateProcess` (script PowerShell con `Stopwatch`) hasta primer frame con ventana visible, medido por marca interna (QPC) + comprobación externa con grabación de pantalla a 120+ fps. "Frío" = primer arranque tras reinicio y tras evictar caché de archivos; también se reporta "templado" |
| RAM | Suma de Working Set **y** Private Working Set del árbol de procesos (`Get-Process` + hijos por PPID, incl. `msedgewebview2`), tras 60 s en reposo con 6 y con 10 terminales; `vmmem`/WSL aparte |
| Latencia tecla→píxel | (1) **Principal e interna**, barata y automatizable: marca QPC en evento de tecla, eco recibido de la PTY y `Present`, descompone app vs PTY vs ConPTY. (2) **Validación externa opcional** (decisión del usuario, 2026-11-18: Typometer descartado por excesivo): vídeo a cámara lenta con el móvil (~20 muestras, también en Windows Terminal) solo si dos candidatos quedan a < 5 ms. Entrada del SO, compositor y monitor son comunes a todos los candidatos y no alteran la comparación. Típica 80x50 y pantalla completa |
| fps / rendimiento | `cat` de archivo de 100 MB y `seq 1 5000000`; tiempo total (MB/s), frames presentados (contador interno / PresentMon) y p99 de tiempo de frame; render de `claude` con scroll largo y comprobación visual de restos/parpadeo |
| CPU en reposo | 5 min con 6 sesiones `claude` inactivas: CPU media del árbol, wakeups, uso de GPU |
| Corrección | Checklist: color verdadero, alt-screen, ratón SGR, paste, foco, Shift+Enter, DEL, redimensionado sin duplicar pantalla, cierre sin colgar |

**Criterios** (en este PC; "Pasa" = F1 elegible como destino)

| Métrica | Pasa | Marginal | Falla |
|---|---|---|---|
| Arranque en frío | < 300 ms | 300–500 ms | > 500 ms |
| Latencia ext. p50 | ≤ 30 ms (y ≤ Windows Terminal) | 30–50 ms | > 50 ms |
| Latencia interna app | < 10 ms | 10–16 ms | > 16 ms |
| RAM, 10 terminales | < 150 MB | 150–250 MB | > 250 MB |
| Scroll masivo | ≥ 60 fps, p99 frame < 16,7 ms | 30–60 fps | < 30 fps o artefactos |
| CPU reposo | < 1 % | 1–3 % | > 3 % |

**Reglas de decisión**: (i) F1 pasa si todas las métricas son "Pasa" o "Marginal" sin ningún "Falla" y la corrección es completa en alguna de las rutas. (ii) Si F1 falla en RAM/arranque/fps y F2 cumple "Marginal": se documenta, se pregunta al usuario (decisión cara) antes de aceptar Tauri. (iii) La ruta (b) "gana claramente" si su latencia p50 externa es ≥ 30 % o ≥ 10 ms menor que (a) **y** el render de `claude` no tiene restos ni parpadeo con (a) sin variables de entorno de repintado; entonces el ayudante-dueño-de-PTYs pasa a MVP, en caso contrario queda en v2.

**Presupuesto (timebox) 10 días laborables, tope duro**: días 1–2 harness de medición y línea Windows Terminal; día 3–4 F2 (Tauri, ruta a); días 5–8 F1 (GPUI, ruta a; punto de control al día 6: un terminal con `claude` renderizando; si no, se activa WPF); día 8–9 ayudante mínimo y ruta (b); día 10 informe y recomendación final. Cada prototipo se descarta o se reduce a referencia; no se amplía hasta el PRD/arquitectura.

## 6. Riesgos y preguntas abiertas

**Riesgos**: API de `gpui-pre` inestable y dependencia de un tercero; ConPTY (par de DLLs desincronizado, cuelgues al cerrar, UTF-8 partido) y frontera WSL, que proyectos con equipo parchean a diario [VB]; cambios de Claude Code (hooks, `claude --bg`/`agents --json` en vista previa); tentación de convertir el editor en IDE; IME/teclado de GPUI en Windows sin verificar; licencias (Runner pasó de GPL a MIT en 2026-09; verificar antes de reutilizar código; no copiar `crates/terminal` de Zed, GPL).

**No verificado** (a resolver en el spike): DEC 2026/Kitty/foco en `alacritty_terminal` 0.26 y en el control de Windows Terminal embebido; qué crate PTY usan tty7/Runner en Windows con `wsl.exe`; si ConPTY deja pasar teclado Kitty a un host propio; RAM real de Tauri/WebView2 con 6 terminales; latencia real de xterm.js.

**Preguntas abiertas para el usuario**: (1) ¿Aceptas tope de 10 días para el spike? (2) ¿Si solo Tauri cumple marginalmente, prefieres entregar antes (MVP) y migrar la piel después, o esperar GPUI? (3) ¿Hardware de referencia (GPU/pantalla, Hz) para fijar los objetivos de latencia? (4) ¿Distribución solo personal (SmartScreen sin firma aceptable)?

## 7. Discrepancias con las directrices

1. **El "suelo de ConPTY" no está probado como tal.** Los 33–87 ms de Chad Austin miden terminales completos (DWM, render, ConPTY) con WSL1/Emacs; no aíslan ConPTY. Es hipótesis razonable ([RZ] lo marca [J]) y el spike la contrasta con la medición interna descompuesta. De ahí que el objetivo <10 ms extremo a extremo sea poco realista en Windows y lo parta en interno <10 ms / externo ≤ 30 ms.
2. **WPF como plan B no evita ConPTY**: `Microsoft.Terminal.Wpf` también va sobre ConPTY (salvo que admita un `ITerminalConnection` propio con la ruta b, no verificado), tiene *airspace* y paquetes beta. Es plan B de UI, no de latencia; el ayudante-dueño-de-PTYs es el mitigador real.
3. La ruta (b) no es "gratis": `wsl.exe` con pipes añade su propio relevo; solo la medición dirá si gana.
