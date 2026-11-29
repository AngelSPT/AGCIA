# 90 — Helper: handshake con timeout fuera del lock y adiós a `is_some()+unwrap()`
**Objetivo:** Que un WSL colgado solo afecte a su proyecto: el handshake del helper sale de `conns.lock()` y lleva timeout; se elimina el patrón `is_some()+unwrap()`.
**Cubre:** FR-75 (R1, R7) · S208 (parcial).
**Referencias:** architecture §14.2 (FR-75 R1/R7); R65.
**Dependencias:** 88 (misma zona `tree.rs`)
**Paralelizable con:** 89 (ola 4; zonas disjuntas).
**Archivos a tocar (90):** `crates/agm-core/src/tree.rs` (`HelperPool::conn`, `Conn`), `crates/agm-core/src/helper_client.rs` (`connect` con timeout), `crates/agm-ui/src/tabs/*` (solo el sitio de `is_some()+unwrap()`, `tabs.rs:2976` original).
**No tocar:** `conpty.rs` (91), árbol incremental (88, ya fusionada).
**Alcance — incluye:**
- `conn()`: reservar bajo el lock una entrada `Connecting(Arc<…>)`, soltar el lock, hacer `spawn + Hello` fuera (hilo de la petición) con timeout 5 s (lectura en hilo + canal + `recv_timeout`; al vencer se mata el proceso del helper) y publicar el resultado; peticiones concurrentes a la misma distro esperan la misma conexión y otras distros no esperan nada.
- Un proyecto cuyo helper no responde muestra «sin conexión» y reintenta con el backoff existente (sin tocar el de las demás pestañas).
- `lock().unwrap()` restantes de `tree.rs`/`helper_client.rs` → `lock_ok`. R7: `if let Some(..)` en lugar de `is_some()`+`unwrap()`.
**No incluye:** cola de escritura de la PTY (91), cambios de protocolo.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Helper simulado que nunca responde al `Hello`: nadie más se bloquea, el hilo queda limpio, el proceso se mata (R65).
2. No dejar procesos `wsl.exe` huérfanos al vencer el timeout.
3. El orden de `gen` y `dead` de `Conn` debe seguir coherente con `hook_decide` (generación).

**Criterios de aceptación**
- Given un helper que nunca responde, When otra pestaña pide árbol/panel/scroll, Then responde con normalidad y la afectada muestra «sin conexión» con reintento (FR-75 AC1).
- Given el código, Then ninguna ruta toma `conns.lock()` durante E/S de red o de proceso (FR-75 AC3; test + revisión).
- Given `grep` de `is_some()` seguido de `unwrap()` sobre el mismo valor en `agm-ui`, Then 0 resultados (FR-75 AC4).
- Given el timeout vencido, Then el proceso del helper simulado queda terminado.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
**Pruebas:** unitarias con `spawn` simulado (cuelgue, lento, fallo); prueba en WSL real con un helper falso (`sleep`). QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-75, R65.

## 🔗 Relacionado
[[88-arbol-wsl-incremental]] · [[91-terminal-io-robusto]] · `docs/prd.md` §2g · `docs/architecture.md` §14
