# 87 — Pánicos, mutex sin envenenar y verificación del clic en toast
**Objetivo:** Dejar rastro de cualquier pánico y que no tumbe la UI: hook de pánico a `agm.log`, `parking_lot`/`lock_ok` en lugar de `lock().unwrap()`, y comprobar en Windows real el clic en el toast.
**Cubre:** FR-76 (R2, R6) · S209, S253, S259.
**Referencias:** architecture §14.2 (FR-76); S253, S259; R66, R68.
**Dependencias:** 85, 86
**Paralelizable con:** 88 (ola 3; 88 toca proto/helper/`tree.rs`/`tree_view`, esta no).
**Archivos a tocar (87):** `crates/agm-core/src/diag.rs` (nuevo; `install_panic_hook`, `lock_ok`), `crates/agm-core/src/{session,conpty,term,…}.rs` (solo `lock().unwrap()`), `crates/agm-ui/src/**` (misma sustitución), `crates/agm-app/src/main.rs` (instalar el hook), `crates/agm-core/Cargo.toml`/`agm-ui` (`parking_lot`).
**No tocar:** `crates/agm-core/src/tree.rs`, `helper_client.rs` (los convierten 88 y 90).
**Alcance — incluye:**
- `install_panic_hook(log)`: `std::panic::set_hook` que escribe mensaje, ubicación, hilo y `Backtrace::force_capture()` en `%LOCALAPPDATA%\agm\logs\agm.log` y, si la UI vive, avisa por el mecanismo de toasts o la línea de estado; se instala antes de crear la ventana.
- `TermState` y los estados compartidos de UI/terminal a `parking_lot::Mutex` (sin poisoning); donde se mantenga `std::sync`, `lock_ok(&Mutex<T>)` = `unwrap_or_else(PoisonError::into_inner)`. `cargo deny` debe seguir en verde (licencias).
- Resultado: 0 `lock().unwrap()` en `term_view/`, `tabs/`, `session.rs`, `conpty.rs`; el resto de archivos fuera de zona de otras stories también.
- R6: prueba real en Windows del clic en un toast (centro de notificaciones y emergente) con una sesión externa: ¿enfoca la sesión? Se registra en el informe de QA. Si NO enfoca, el orquestador abre la story 96 (plan B); esta story no implementa `agcia://`.
**No incluye:** `agcia://` (96), conversión de `tree.rs`/`helper_client.rs` (88/90).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Cambiar el tipo de mutex cambia la API de `lock()` (sin `Result`): tocar cada llamador; los `Condvar` de `std` no se mezclan con `parking_lot::Mutex`.
2. El hook no debe bloquear ni entrar en bucle si el pánico ocurre dentro del logger.
3. Toast: la prueba exige escritorio desbloqueado y un toast real; registrar el resultado aunque sea negativo.

**Criterios de aceptación**
- Given un pánico inducido en un hilo secundario (hook de prueba bajo `test-hooks`), Then queda traza en `agm.log`, la app sigue y el mutex es usable (FR-76 AC1).
- Given `grep -rn 'lock().unwrap()' crates/agm-ui/src/term_view crates/agm-ui/src/tabs`, Then 0 resultados (FR-76 AC2).
- Given un pánico dentro de un `Task` de GPUI, Then también hay traza (R66).
- Given un toast real, When se hace clic, Then el informe QA documenta si enfoca la sesión y la decisión sobre el plan B (FR-76 AC3).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias de `diag` (hook, `lock_ok` con mutex envenenado), prueba de pánico inducido; Windows real para el toast. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-76, S253, S259, R66, R68.

## 🔗 Relacionado
[[85-dividir-tabs]] · [[86-dividir-term-view]] · [[96-toast-plan-b-condicional]] · `docs/prd.md` §2g · `docs/architecture.md` §14
