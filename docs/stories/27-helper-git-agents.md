# 27 — Helper: estado de git y `claude agents --json`
**Objetivo:** exponer rama/estado de git y el listado de agentes de Claude al core, sin UI.
**Cubre:** FR-11 (git), base de la reconciliación de FR-12; S36.
**Dependencias:** 12. Hito v1-03; puede ir en paralelo con la 25 (o con la 26 si solo corre una de las dos).
**Alcance — incluye:**
- `0x0C GitStatus` → `0x8C GitInfo` (`git status --porcelain=v2 --branch -z`, timeout 2 s, `GIT_OPTIONAL_LOCKS=0`, `exec` directo, ≤ 2000 rutas; no repo = `Error code:"norepo"`).
- `0x0D AgentsList` → `0x8D AgentsData` (stdout crudo de `claude agents --json`; fallo o comando inexistente = `0x8F Error`, sin bloquear).
- `features` `"git","agents"` en `HelloOk`; la app solo emite la trama si figura (helper antiguo = aviso, nunca bloqueo).
- `agm-core`: pedir git al abrir pestaña y tras `FsEvent` con debounce de 500 ms; parser tolerante de `GitInfo` y de `AgentsData` en `agm-core::claude`; `Event::Git` y datos de agentes para la 28. Carpetas Windows: `git` local si existe; si no, «n/d» (S36).
- Casos en `tests/wsl_hostile.rs` para rutas con `$`, `;`, saltos de línea y espacios en `root`.
**No incluye:** mostrar la rama/marcas (32); modelo de estado (28).
**Criterios de aceptación**
- Given un repo con cambios staged, modificados y sin seguimiento, When pido `GitStatus`, Then `GitInfo` informa rama, ahead/behind y recuentos correctos; en un repo con 5000 cambios devuelve ≤ 2000 rutas con indicador de truncado.
- Given una carpeta que no es repo, Then responde `norepo` y la app lo trata como «sin git».
- Given `git` colgado (simulado), Then responde `Error` a los 2 s y el helper sigue atendiendo.
- Given `claude agents --json` ausente, Then `0x8F` y la app degrada sin error visible.
- Given 10 `FsEvent` en 500 ms, Then se emite una sola consulta de git.
**Cómo verificar:** tests del helper y del core; `cargo test --test wsl_hostile`; repo de prueba con rutas hostiles.
**Notas de arquitectura:** §4 (tablas 0x0C/0x0D), §8.2 (Git, reconciliación).
