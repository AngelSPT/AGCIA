# 96 — Toast: plan B de activación `agcia://` (condicional)
**Objetivo:** SOLO si la prueba real de la story 87 muestra que el clic en el toast no enfoca la sesión: protocolo `agcia://` registrado en HKCU que envía el foco a la instancia en marcha.
**Cubre:** FR-76 (R6) · S259, A12.
**Referencias:** architecture §14.2 (FR-76); R68.
**Dependencias:** 87 (y resultado negativo de su QA)
**Paralelizable con:** 95 (ola 7).
**Archivos a tocar (96):** `crates/agm-ui/src/toast.rs`, `crates/agm-core/src/notify.rs`, `crates/agm-app/src/main.rs` (instancia única/argumento `agcia://focus/<sesión>`), registro HKCU (`--register-notifications`/`--uninstall-notifications`).
**No tocar:** todo lo demás.
**Alcance — incluye:**
- Registro idempotente de `HKCU\Software\Classes\agcia` (solo HKCU) y `--uninstall-notifications` lo deshace.
- El toast usa `activationType="protocol"` con `agcia://focus/<sesión>`; el segundo proceso reenvía el foco a la instancia en marcha (canal local) y sale.
- Validar la URL (solo `focus` y sesión con charset acotado); sin inyección.
**No incluye:** otras acciones de protocolo.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Una segunda instancia no debe abrir una ventana ni tocar `state.json`.
2. Seguridad: otro programa puede lanzar `agcia://…`: solo se acepta `focus/<id válido>`.
3. Windows real obligatorio.

**Criterios de aceptación**
- Given un toast de una sesión, When se hace clic (emergente y centro de notificaciones), Then se enfoca la pestaña y el panel de esa sesión (Windows real).
- Given `agcia://focus/../x` o esquemas inválidos, Then se ignoran.
- Given `--uninstall-notifications`, Then no quedan claves ni archivos.
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** validación de URL (unitarias) y Windows real. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-76, R68.

## 🔗 Relacionado
[[87-panico-mutex-toast]] · [[97-cierre-v1-6-nfr]] · `docs/prd.md` §2g · `docs/architecture.md` §14
