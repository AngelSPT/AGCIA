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
