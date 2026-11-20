# 28 — Modelo de estado de sesiones (backend del panel)
**Objetivo:** convertir los hooks en un estado por sesión y por proyecto, reconciliado con `claude agents --json`, sin UI.
**Cubre:** FR-12 (modelo y reconciliación), S8/P6 (mapeo por `cwd`), S34.
**Dependencias:** 26, 27. Hito v1-04 (la UI espera a la puerta estética; este backend no).
**Alcance — incluye:**
- Modelo por `session_id`: `{cwd, project?, state, since, pending?, last_event}`; `state ∈ Working | WaitingPermission | WaitingInput | Done | Error | Ended | Unknown`; transiciones de architecture §8.2 (`UserPromptSubmit/PreToolUse→Working`, `PermissionRequest→WaitingPermission`, `Notification(idle/input)→WaitingInput`, `Stop→Done`, `StopFailure→Error`, `SessionEnd→Ended`, purga a los 10 min).
- Estado de proyecto = el de mayor prioridad (permiso > error > espera > trabajando > terminado).
- Mapeo a proyecto por `cwd` con prefijo más largo sobre rutas normalizadas (`/mnt/c/x` ↔ `C:\x`, sin resolver symlinks); sin coincidencia = sesión «externa».
- Reconciliación con `AgentsList` al conectar, cada 30 s mientras haya sesiones no terminales y tras un hueco de eventos; sesiones locales ausentes y sin eventos > 2 min pasan a `Ended`; si el comando falla se omite. Nunca se raspa pantalla.
- `Event::Sessions(Snapshot)` incremental del core a la UI; la UI no interpreta hooks.
- Lógica pura y testeable en `agm-core` (sin UI ni helper real).
**No incluye:** UI del panel (29), bandeja (30), notificaciones (31).
**Criterios de aceptación**
- Given la secuencia `UserPromptSubmit → PermissionRequest → PreToolUse → Stop`, Then los estados son Working → WaitingPermission → Working (pending limpio) → Done.
- Given dos sesiones en un proyecto (una en espera de permiso, otra trabajando), Then el proyecto muestra WaitingPermission.
- Given `cwd` `/mnt/c/Users/x/proy/sub` y un proyecto `C:\Users\x\proy`, Then se asigna; con `/home/a/otro` sin pestaña, es «externa»; con proyectos anidados gana el prefijo más largo.
- Given `AgentsData` con una sesión desconocida, Then se crea `Unknown/Working`; una local sin eventos > 2 min y ausente pasa a `Ended`.
- Given el evento `PermissionRequest` en el helper real, Then el snapshot llega al core en < 1 s.
**Cómo verificar:** tests unitarios con muestras del test de contrato; prueba de integración con helper en WSL y un `claude` real en tmux de prueba.
**Notas de arquitectura:** §8.2 (estado por sesión, reconciliación).
