# Historia 193 · Preparar el puerto antes de emitir el QR

Como operador del PC quiero comprobar la ruta Windows → WSL mientras preparo el piloto de Mobile S4b (`eeeb16a`), conservando los 60 segundos para escanear. Referencias en [PRD §12](../prd.md) y [arquitectura §23](../architecture.md).

## Criterios de aceptación

1. **FR-134.** `--defer-qr` es opcional, sin valor y sin repeticiones. Requiere `--origin` y consola interactiva. Anunciar solo la URL de loopback, el origen y la espera. Durante la preparación no hay secreto, QR, credenciales ni consulta de sesiones.
2. **FR-134.** Las conexiones aceptadas en espera quedan cerradas a las operaciones aunque se complete la petición tras emitir el QR. Responder 403 para un nombre incorrecto y 503 para el exacto. Verificar correlación y `no-store` desde Windows al mismo puerto.
3. **FR-135.** Solo la orden local `invite` genera la invitación de §22 con plazo completo. Rechazar la repetición incluso tras caducar o revocar. `revoke` durante la espera cancela la emisión definitivamente. `quit` cierra el auxiliar.
4. **NFR-14.** Conservar las cinco operaciones, el consentimiento, la revocación y los modos 191 y 192. Documentar el ensayo de preparación local y los límites pendientes de S4c.

## Verificación

Probar con datos sintéticos, PTY, espera superior a 60 s y QR decodificado. Incluir una conexión parcial, cancelación y el laboratorio HTTPS de §22. Sin tocar Android, la red privada, las instalaciones ni los dispositivos.
