# 17 — Marca AGCIA en la app (icono y nombre visible)
**Objetivo:** que el programa se identifique como AGCIA: icono en el `.exe`, la ventana y la barra de tareas, y nombre visible en la UI.
**Cubre:** decisión S24 (`PROJECT-STATE.md`); `brand/README.md`.
**Dependencias:** 16.
**Alcance — incluye:**
- `brand/icons/agcia.ico` incrustado como recurso en el `.exe` (build script de `agm-app`, p. ej. `winres`/`embed-resource`, licencia MIT/Apache; `cargo deny` debe pasar).
- Icono de la ventana y de la barra de tareas (WM_SETICON grande y pequeño, o vía gpui si lo soporta), correcto también en el `.exe` sin consola.
- Título de ventana «AGCIA» (con el proyecto activo si ya se mostraba, p. ej. «AGCIA — <proyecto>»).
- Nombre visible: textos de UI, avisos, `--help`/`--version` y documentación de usuario (README/bench README donde nombre el programa) dicen AGCIA. Nombre del ejecutable distribuido: `agcia.exe` si es barato (bin name) sin romper el harness (`bench/*.ps1` y `scripts/*` deben seguir funcionando: actualizar rutas por defecto).
**No incluye (decisión: `agm` se queda por dentro):** crates `agm-*`, socket tmux `agm`, `%LOCALAPPDATA%\agm`, `agm-helper`, `state.json`, sesiones tmux existentes. Nada que obligue a migrar estado del usuario.
**Criterios de aceptación**
- Given el `.exe` release, When lo veo en el Explorador, Then muestra el icono AGCIA.
- Given la app abierta, Then la ventana y la barra de tareas muestran el icono AGCIA (16/32 px nítidos) y el título contiene «AGCIA».
- Given el estado y las sesiones existentes del usuario, When abro la nueva versión, Then se reengancha igual que antes (sin migración).
- Given `bench/*.ps1` y `scripts/check.sh`, Then siguen funcionando con el nuevo nombre de ejecutable.
**Notas de arquitectura:** architecture §5 (reglas), sin cambios en agm-core.
