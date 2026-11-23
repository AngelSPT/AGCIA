# 31 — Notificaciones de Windows
**Objetivo:** avisar con un toast cuando una sesión pasa a espera y llevar al terminal con un clic.
**Cubre:** FR-15, A12, S34.
**Dependencias:** 29. Hito v1-06.
**Alcance — incluye:**
- Toast WinRT (`windows` crate) con AUMID `AGCIA` registrado en HKCU (DisplayName + icono de la marca); clic → manejador `Activated` en proceso → `Command::Focus{project, session}`.
- Solo al pasar a `WaitingPermission | WaitingInput | Error`; deduplicación por sesión+estado; sin notificar si la ventana está enfocada en ese panel.
- Plan A12: si la activación en proceso falla en una app sin empaquetar, protocolo `agcia://` con instancia única (documentado y probado antes de darlo por hecho).
- El registro del AUMID se retira con un comando de desinstalación; nada del estado del usuario cambia.
**No incluye:** toasts con la app cerrada (A4/S34).
**Criterios de aceptación**
- Given una sesión que pide permiso con la ventana en segundo plano, Then aparece el toast en < 1 s y su clic enfoca la pestaña/panel correcto.
- Given la ventana enfocada en ese panel, Then no hay toast.
- Given dos eventos iguales seguidos, Then un solo toast.
- Given el toast activado desde el centro de notificaciones con la app aún abierta, Then funciona (o se aplica el plan `agcia://`).
**Cómo verificar:** manual en escritorio desbloqueado; test unitario de la deduplicación; revisar la clave HKCU del AUMID.
**Notas de arquitectura:** §8.2 (notificaciones), A12.

## Implementación (Dev, 2026-11-23)
**Piezas**
- `agm-core::notify` (sin UI, testeable en Linux): `Notifier::observe(snapshot, WindowCtx)` -> `Vec<ToastRequest>`; `toast_xml` (plantilla `ToastGeneric` con escape XML) y `toast_tag` (hash FNV de la sesión, 16 hex: un toast nuevo de la misma sesión sustituye al anterior en el centro de notificaciones). 9 tests unitarios (estados avisables, dedup, re-aviso tras salir del estado, dedup por sesión, ventana enfocada, externas, escape XML, purga).
- `agm-ui::toast` (Windows): `ToastHost` = un hilo propio (MTA) bloqueado en un canal; posee los toasts vivos (24 máx.) con su manejador `Activated`; registra el AUMID en el primer aviso. Sin temporizadores ni sondeos (NFR-6).
- `agm-ui::tabs`: `toast_new` se llama con cada `Event::Sessions`; `activate_from_toast` (clic) = `raise_main_window` (restaura si está minimizada + `SetForegroundWindow`) + `focus_session` (= `Command::Focus{project, session}`); sesión externa o proyecto ya cerrado = pestaña Panel. `window_active` se mantiene con `observe_window_activation` (evento, no sondeo).
- `agm-app`: `agcia --register-notifications` (crea el AUMID sin esperar al primer aviso) y `agcia --uninstall-notifications`.
- `WorkspaceConfig.log` pasa a `Send + Sync` (el hilo del toast registra errores en `agm.log`).

**AUMID en HKCU (idempotente, único cambio fuera de la app)**
- Clave: `HKCU\Software\Classes\AppUserModelId\AGCIA` con `DisplayName=AGCIA` e `IconUri=%LOCALAPPDATA%\AGCIA\agcia-128.png` (PNG de la marca incrustado en el exe y copiado allí si falta o difiere). Registrar dos veces deja lo mismo (comprobado).
- **Revertir:** `agcia --uninstall-notifications`, o a mano: `reg delete "HKCU\Software\Classes\AppUserModelId\AGCIA" /f` y borrar `%LOCALAPPDATA%\AGCIA`. Revisar: `reg query "HKCU\Software\Classes\AppUserModelId\AGCIA"`.

**Supuestos**
- S31-1: «sin notificar si la ventana está enfocada en ese panel» = ventana activa Y pestaña del proyecto de la sesión visible (no el Panel global). No se distingue el panel `claude` concreto dentro de la pestaña (con varios paneles el listado no casa sesión y panel, D5 de QA 29); el usuario ve la pestaña entera.
- S31-2: una sesión que YA está en un estado avisable cuando llega la primera instantánea tras abrir la app sí avisa (si la ventana no está mirándola); el estado visto se registra aunque se suprima el aviso (perder el foco después no lanza un aviso viejo).
- S31-3: sesiones externas (sin pestaña) también avisan (título con el nombre de su carpeta); su clic lleva al Panel global.
- S31-4: texto del toast: título «<proyecto>: Claude pide permiso | espera tu respuesta | terminó con error»; cuerpo = herramienta y resumen pendiente (permiso, máx. 160 car.), `detail` del `StopFailure` (error) o un texto fijo (espera). Sin botones de acción (permitir/denegar es la story 30).
- S31-5: la prueba de dedup «dos eventos iguales seguidos» se cubre en el modelo (`Notifier`); el panel ya no emite instantánea si nada visible cambió (S51), y aun así `Notifier` no repite.

**Plan A12 (`agcia://`): NO implementado, a la espera de la verificación manual.** Se probó que compila y que el AUMID se registra; la activación en proceso (clic en el toast y desde el centro de notificaciones con la app abierta) solo se puede comprobar con el escritorio desbloqueado y libre (durante este desarrollo estaba en uso: `idle=0 s`), así que no se ha podido verificar. Si el clic desde el centro de notificaciones no dispara `Activated`, el plan es: registrar `HKCU\Software\Classes\agcia` (URL protocol, `shell\open\command` = `agcia.exe --activate "%1"`), toast con `activationType="protocol" launch="agcia://focus?project=..&session=.."`, e instancia única (mutex con nombre + canal con la instancia viva) que reenvía a `activate_from_toast`. No se implementa a ciegas para no dejar código sin probar (la story exige probarlo antes de darlo por hecho).

**Verificación manual pendiente (escritorio desbloqueado)**
1. Ventana en segundo plano o minimizada + sesión `claude` que pide permiso: toast en < 1 s; clic -> restaura la ventana y enfoca la pestaña/panel `claude` correcto.
2. Ventana enfocada en la pestaña de esa sesión: sin toast. En la pestaña Panel u otra pestaña: sí hay toast.
3. Dos instantáneas iguales seguidas: un solo toast.
4. Toast ya en el centro de notificaciones (pasado el aviso emergente) -> clic con la app abierta: si falla, aplicar A12.
5. `reg query` del AUMID tras el primer toast; `--uninstall-notifications` lo retira.
