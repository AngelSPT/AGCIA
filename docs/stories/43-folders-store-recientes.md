# 43 — Almacén de carpetas: favoritas y recientes (núcleo, S57, S64)
**Objetivo:** el núcleo sin UI de FR-29/30: `folders.json`, recientes (MRU, tope 10) y favoritas, apertura/enfoque y comprobación de existencia.
**Cubre:** FR-29/30 (núcleo), NFR-1, NFR-6; S57, S64.
**Dependencias:** 39 (evitar conflictos en `agm-core`/`tabs.rs`). Paralelo con 41; no toca UI. La 44 depende de ella.
**Alcance — incluye:**
- `agm-core::folders` (`FolderBook`, puro): `<state_dir>/folders.json` = `{version:1, favorites:[{path}], recents:[{path, at_ms}]}`; clave = `to_wsl(origin)` (minúsculas ASCII solo bajo `/mnt/<unidad>/`); recientes MRU sin duplicados, tope 10, favoritos fuera del tope; operaciones `touch`, `pin/unpin`, `remove_recent`, `clear_recents`.
- `write_atomic(dir, nombre, bytes)` (tmp + `sync_all` + `rename`) extraído de `state::save` y compartido; lectura tolerante (ilegible ⇒ vacío + `.bad`; `version` mayor ⇒ se ignora sin sobrescribir; rutas inválidas se descartan); guardado en hilo de fondo.
- `touch` en `open_folder` con éxito (no al restaurar, no en CLI efímeras, no si falla `check`); `open_or_focus(path)`: activa la pestaña existente (sube a recientes) o `open_folder`.
- Existencia: Windows con `fs::metadata`; WSL en UN lote `exec_command("sh","-c",…)` con argv separados y caché 30 s.
**No incluye:** menú «Archivo», paleta, atajos, selector nativo (story 44); cambios en `state.json`.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Escritura atómica: corte a mitad no deja `folders.json` truncado; `state::save` sin regresión tras extraer `write_atomic`.
2. Rutas hostiles (espacios, comillas, `$()`, ñ, UNC `\\wsl$\…`) en la comprobación por lote (`tests/wsl_hostile.rs`).
3. Normalización: misma carpeta por `C:\x`, `c:\X` y UNC no duplica; sin distinguir mayúsculas en Windows.
4. El guardado no bloquea el hilo de UI ni añade temporizadores.

**Criterios de aceptación**
- Given abrir A, B, A, Then los recientes son A, B; persisten al reiniciar y respetan el tope de 10; una favorita sigue en recientes.
- Given un `folders.json` corrupto o de versión mayor, Then la app arranca con listas vacías sin sobrescribir el fichero mayor.
- Given una carpeta ya abierta, Then `open_or_focus` la enfoca sin duplicar; una inexistente se marca como tal sin error.
- Given rutas hostiles, Then los tests de `wsl_hostile` pasan.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh` (tests unitarios y de fixtures); prueba de corte de escritura. QA valida contra FR-29/30 y §9.3.
**Notas de arquitectura:** §9.3; S57, S64.

## 🔗 Relacionado
[[39-bugs-consola-insignia-orden]] · [[44-menu-archivo-favoritos]] · `docs/prd.md` FR-29, FR-30
