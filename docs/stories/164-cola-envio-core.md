# 164 — Cola de prompts y envío a varias sesiones: modelo
**Objetivo:** Módulo puro `agm_core::promptq` con las colas por sesión, las decisiones de despacho, la planificación del envío múltiple y su persistencia (`queues.json`).
**Cubre:** FR-107 (S329, S330) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-core/src/panel.rs` (`SessionState`, `Snapshot`, `Pending`, `seq`); `folders.rs` (patrón de almacén); story 151.
**Dependencias:** 151. **Paralelizable con:** 160.
**Archivos a tocar:** `crates/agm-core/src/{promptq.rs,lib.rs}`.
**No tocar:** `panel.rs` (solo lectura de tipos); UI.

**Supuestos**
- S329: elegible = `SessionState::Done` sin `pending` (en `WaitingInput` un envío respondería al diálogo del TUI); envío múltiple y cola entregan con Intro.
- S330: un despacho por transición a `Done`; «en vuelo» hasta ver `Working` (evita doble despacho con hooks duplicados); tras reiniciar todas las colas arrancan **en pausa**; ≤ 20 prompts de ≤ 8 KiB por sesión; `queues.json` en la carpeta de estado, escritura atómica, clave `session_id`; contiene prompts del usuario: solo local.
- `plan_send(sessions, estados) -> {now:[..], queued:[..], skipped:[..]}` para el envío múltiple.

**Criterios de aceptación**
- Given 3 sesiones elegidas de 5, Then `plan_send` entrega exactamente a las que están `Done`; una `Working` queda en cola (AC1, AC2).
- Given una cola de 3 prompts, Then se despachan en orden uno por transición y se detienen al pausar; reordenar y borrar funcionan (AC3).
- Given cerrar la sesión, Then `drop(session)` descarta o conserva su cola según la elección (AC4).
- Given hooks duplicados o fuera de orden, Then no hay doble despacho; tras reiniciar la cola está en pausa.
- Given `queues.json` corrupto, Then colas vacías con aviso sin pánico.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
