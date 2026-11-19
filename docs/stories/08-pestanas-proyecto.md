# 08 — Pestañas por proyecto
**Objetivo:** abrir, cerrar y reordenar pestañas de proyecto (carpeta Windows o WSL), cada una con su terminal.
**Cubre:** FR-4, FR-9 (pestañas), FR-3.
**Dependencias:** 07.
**Alcance — incluye:** modelo proyecto/pestaña en `agm-core`; selector de carpeta; traducción `C:\…`↔`/mnt/c/…` (S19); sesión `<proyecto>-<n>`; arrastrar/atajos para reordenar; persistencia de orden. **No incluye:** divisiones, árbol, visor.
**Criterios de aceptación**
- Given 3 carpetas (2 WSL, 1 Windows), When las abro, Then hay 3 pestañas con su terminal en el cwd correcto.
- Given pestañas reordenadas y cerradas, When reabro la app, Then orden y cwd se restauran; cerrar una pestaña no mata la sesión tmux hasta pedirlo explícitamente.
- Given sesiones `agf`, Then no se renombran ni listan como del proyecto.
**Cómo verificar:** `cargo.exe test -p agm-core model::`; manual con 3 carpetas; `tmux -L agm ls`.
**Notas de arquitectura:** architecture §2; PRD P6.
