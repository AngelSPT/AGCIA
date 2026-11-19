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
v1: spike de decisión del hook (A2) · helper: hooks/git/status line (FR-11) · panel global de estado (FR-12) · bandeja de permisos (FR-13) · coste/tokens (FR-14) · notificaciones (FR-15) · integración `agf` (FR-16) · edición ligera (FR-17) · parche vsync de GPUI.
v2: PTYs en el helper (FR-18) · pulido de rendimiento (FR-19).
