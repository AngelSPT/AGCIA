# 03 — Ventana GPUI y primer frame
**Objetivo:** `agm-app` abre una ventana GPUI con fondo inmediato y mide el primer frame, sin crear ninguna PTY.
**Cubre:** NFR-1 (parcial), NFR-6 (línea base).
**Dependencias:** 01.
**Alcance — incluye:** `agm-app::main`, ventana en `agm-ui` con fondo oscuro, marca QPC `first_frame_ms` (variable `AGM_STATS=1`, como en el spike), `bench/startup.ps1` apuntando al exe; logging en `%LOCALAPPDATA%\agm\logs`. **No incluye:** terminales, pestañas, estado.
**Criterios de aceptación**
- Given build release, When `startup.ps1` (1 frío + 10 templados), Then primer frame p50 templado < 300 ms (marginal ≤ 500, S: ≈290 ms son GPUI/DirectX).
- Given la app abierta 5 min sin interacción, When `idle.ps1` (n ≥ 3), Then CPU media < 1 % (línea base 0,75–0,90 %).
- Given cierre de ventana, Then no quedan procesos huérfanos.
**Cómo verificar:** `scripts/sync-win.sh && powershell.exe -File …\bench\startup.ps1 -Exe <agm-app.exe>`; `idle.ps1 -Exe … -Minutes 5` ×3; adjuntar JSON a `bench/results`.
**Notas de arquitectura:** architecture §3 (arranque), §5 filas NFR-1/NFR-6; spike-decision §4.
