# Prompt inicial — Gestor multiproyecto para Claude Code

> Pega este documento como primer mensaje en Claude Code dentro de este proyecto
> (o di: "lee PROMPT-INICIAL.md y arranca el ciclo"). Sigue las reglas AGF de
> CLAUDE.md: empieza por análisis y PRD, no por código.

## 1. Contexto

Trabajo cada día con muchos proyectos a la vez (Odoo, webs, agentes) que viven
en `~/PROYECTOS` dentro de WSL (Ubuntu) y algunos en carpetas de Windows. Hoy
abro **una ventana de VS Code por proyecto** solo para tener su árbol de
archivos y varios terminales con **Claude Code** corriendo. Eso consume mucha
memoria, desordena el escritorio y no me deja ver de un vistazo qué proyecto
necesita mi atención.

Quiero una **aplicación de escritorio propia para Windows 11** que sustituya
ese flujo. Ya hay dos investigaciones previas en `docs/investigacion/`; léelas
enteras antes de empezar:

- `Gestores multiproyecto para Claude Code.md` — qué existe en el mercado.
- `Viabilidad de gestor multiproyecto en Rust.md` — viabilidad, stack,
  terminales (ConPTY / WSL), persistencia con tmux, panel por hooks, esfuerzo.

## 2. Requisitos funcionales

1. **Pestañas por proyecto.** Cada pestaña es una carpeta, de Windows
   (`C:\...`) o de WSL (`/home/angel/PROYECTOS/...`). Abrir, cerrar, reordenar.
2. **Árbol de archivos y visor de código** por pestaña: respeta `.gitignore`,
   se refresca solo con los cambios (inotify en WSL), resaltado de sintaxis,
   edición ligera y guardado. **No es un IDE**: para refactorizar está VS Code.
3. **Varios terminales por proyecto**, en divisiones/paneles, donde corre
   `claude` interactivo (el TUI oficial) y también bash normal. Debe
   renderizar el TUI de Claude sin parpadeos ni restos: color verdadero,
   pantalla alternativa, ratón SGR, pegado entre corchetes, eventos de foco,
   Shift+Enter → `\x1b\r`, Backspace → DEL.
4. **Persistencia total.** Al cerrar y volver a abrir, todo vuelve como
   estaba: pestañas, paneles, tamaños, carpetas y **las sesiones de Claude
   siguen vivas** (no se matan al cerrar la ventana). Si murieron (reinicio de
   Windows), se relanzan con `claude --continue` / `--resume`.
5. **Panel global (dashboard).** Vista de todos los proyectos con su estado:
   Claude trabajando, esperando permiso/respuesta, terminado, con error.
   Bandeja de **peticiones entrantes** (permisos pendientes) con opción de
   responder allow/deny desde el panel. Coste/tokens/contexto por sesión si se
   puede. Notificaciones cuando una sesión espera.
6. **Integración con mi framework `agf`** (`~/PROYECTOS/agentic-framework`):
   mostrar la fase y la feature de `PROJECT-STATE.md` de cada proyecto, y
   convivir con las sesiones tmux que lanza `agf start`.

## 3. Requisito prioritario: RENDIMIENTO MÁXIMO

Este es el criterio que manda sobre todos los demás:

- **Se quiere una aplicación nativa.** Arranque casi instantáneo, latencia de
  tecleo mínima, consumo de RAM bajo incluso con 6–10 proyectos y 15–20
  terminales abiertos, renderizado por GPU.
- La investigación previa recomendaba Tauri (WebView2) por rapidez de
  desarrollo, pero midió 100–400 MB de RAM. **Eso no es aceptable como
  destino final.** Solo se acepta una opción no nativa si el análisis
  demuestra con datos que la nativa no es viable, y aun así debe ser lo
  bastante rápida.
- Objetivos orientativos para validar en el spike (ajústalos con criterio):
  arranque en frío < 300 ms, latencia tecla→píxel < 10 ms, RAM < 150 MB con
  10 terminales activos, 60+ fps al hacer scroll de salida masiva.

## 4. Decisión clave: lenguaje y stack

**No des el stack por decidido.** Antes de la arquitectura, haz un análisis
comparativo con evidencia (benchmarks, proyectos reales en Windows, madurez,
estado en noviembre de 2026) de, como mínimo:

1. **Rust + GPUI** (motor de Zed; `gpui-component` trae dock y editor) con
   terminal sobre `alacritty_terminal`.
2. **Rust + otras UIs nativas** (iced, egui, Slint, Makepad, Floem, Xilem…).
3. **C# / .NET + WinUI 3** (nativo de Windows) con un control de terminal
   (p. ej. el de Windows Terminal).
4. **C++ + Qt 6** o C++ directo sobre Direct2D/DirectWrite.
5. **Zig o Odin** con renderizado propio (referencia: Ghostty / libghostty).
6. Como **línea base no nativa**: Tauri v2 + xterm.js (WebGL), para comparar.

Para cada uno: rendimiento, calidad del widget de terminal disponible,
soporte real de Windows y de WSL, esfuerzo hasta el MVP, riesgo de
mantenimiento y licencias. Termina con **una recomendación razonada** y un
**spike técnico** (prototipo mínimo medible: una ventana con 6 terminales
WSL ejecutando `claude` y un árbol de archivos) antes de comprometerse.

## 5. Arquitectura que ya sabemos que conviene (validar, no imponer)

- **Núcleo sin UI** (gestor de PTYs, lanzamiento en WSL, estado de proyectos y
  sesiones, persistencia, bus de eventos), separado de la capa gráfica, para
  poder cambiar la piel sin rehacer el resto.
- **Ayudante dentro de WSL** (binario Linux pequeño, JSON-RPC por stdio de
  `wsl.exe`): árbol de archivos, inotify, git, y receptor de hooks HTTP y del
  status line de Claude. Más adelante puede poseer las PTYs Linux nativas y
  evitar ConPTY.
- **Persistencia de sesiones con tmux en WSL** (socket propio `-L`, tmux.conf
  mínimo apto para Claude: `allow-passthrough on`, `focus-events on`,
  `extended-keys on`) o, como complemento, `claude --bg` + `claude attach`.
- **Panel alimentado por fuentes oficiales**: hooks HTTP de Claude Code
  (UserPromptSubmit, PreToolUse, Notification, PermissionRequest, Stop,
  StopFailure, SessionEnd), status line y `claude agents --json` para
  reconciliar. Nada de raspar la pantalla. Adaptador de Claude aislado en un
  único módulo, tolerante a campos desconocidos.
- **Facturación**: cada panel ejecuta el `claude` interactivo oficial; la app
  solo observa. No usar `claude -p` ni el Agent SDK para simular el chat.
- Riesgos conocidos a tratar: ConPTY (versión de conpty.dll/OpenConsole,
  cuelgues al cerrar, UTF-8 partido), frontera WSL, cambios de Claude Code.

## 6. Fuera de alcance (por ahora)

Depurador, LSP completo, extensiones/plugins, sincronización en la nube,
macOS/Linux como plataforma de escritorio, distribución pública firmada.

## 7. Entregables y orden de trabajo (ciclo BMAD/AGF)

1. **Brief / análisis** con el comparativo de lenguajes y stacks (sección 4).
2. **PRD** (`docs/prd.md`) con requisitos, métricas de rendimiento y criterios
   de aceptación medibles.
3. **Spike de rendimiento** de los 1–2 candidatos finalistas, con mediciones
   reales en este PC (Windows 11 + WSL2 Ubuntu). Documentar resultados.
4. **Arquitectura** (`docs/architecture.md`) con el stack elegido y el porqué.
5. **Épicas y stories**, en este orden de hitos:
   - Fase cero: tmux por proyecto y tmux.conf apto para Claude.
   - MVP: pestañas, árbol + visor, terminales múltiples, guardar/restaurar.
   - v1: ayudante WSL, panel global con hooks, permisos desde el panel, edición.
   - v2: PTYs nativas en el ayudante, pulido de rendimiento.
6. Implementación story a story con QA, actualizando `PROJECT-STATE.md`.

Si alguna decisión es ambigua y cara de revertir, pregúntame; si es barata,
decide, anótalo como supuesto en `PROJECT-STATE.md` y sigue.
