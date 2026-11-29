# 112 — Notificaciones dnd
**Objetivo:** Clic en notificación enfoca ventana, pestaña y sesión; interruptor «No molestar» persistido.
**Cubre:** FR-88 · S219, S289.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 103.
**Paralelizable con:** 110.
**Archivos a tocar:** `agm-ui/src/toast.rs`, `agm-core/src/notify.rs`, `agm-ui/src/tabs/` (despacho de `Focus`), `agm-ui/src/settings_view` (campo `dnd`), barra/paleta (comando).
**No tocar:** Plan B `agcia://` (story 96, solo si se abrió), `agm-proto`.
**Alcance — incluye:**
- `DND: AtomicBool` consultado por `ToastHost` antes de enviar (el estado del panel no cambia); carga/guarda `dnd` en `config.toml`.
- Clic: reutiliza `on_activate` → `Command::Focus{proyecto, sesión}`, restaurando y trayendo al frente la ventana y activando pestaña y panel.
- Interruptor en Ajustes, paleta y barra.
**No incluye:** No incluye: horario de «No molestar» (S219), notificaciones nuevas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Activación desde el centro de notificaciones de Windows (R68/96): verificar en Windows real.
2. Foco robado: usar solo APIs permitidas (el clic del usuario habilita el primer plano).

**Criterios de aceptación**
- Given una notificación de la sesión X de otro proyecto, When clic, Then ventana al frente, pestaña y panel de X activos (AC1).
- Given «No molestar», Then no aparece ninguna notificación y el panel sigue mostrando el estado (AC2).
- Given reinicio, Then persiste (AC3).
- Given 0 notificaciones, Then 0 wakeups extra.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias del estado/decisión; manual en Windows real (toast). QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-88.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
