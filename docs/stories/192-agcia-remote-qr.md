# Historia 192 · Cotejar el destino al vincular AGCIA Remote

Como usuario de Desktop, quiero verificar el destino del alta y la clave de mi dispositivo antes de concederle lectura de un proyecto. Alcance según [PRD §11](../prd.md) y [arquitectura §22](../architecture.md). Referencia de Mobile S4a en `e2cfaa5`.

## Criterios de aceptación

1. **FR-132.** La CLI optativa acepta un solo `--origin` con la forma exacta de §22.1. Ante un origen ambiguo, error de generación o entrada o salida redirigidas, salir sin emitir la invitación. Conservar el enlace en loopback. En modo QR exigir el nombre exacto en una única cabecera Host antes de procesar cada petición.
2. **FR-132.** Mostrar en la consola privada el origen, el proyecto opaco, la huella de instancia y un QR legible con los seis campos de §22.2. Omitir el secreto en texto plano. El plazo del secreto es el de la CLI, como máximo 60 s. Se admite una sola alta.
3. **FR-133.** El cliente de prueba verifica origen, vencimiento y certificado antes de entregar el secreto. Debe cotejar la huella de la instancia tras el alta y abortar ante diferencias. El PC exige la aprobación de la solicitud concreta tras comprobar la huella del cliente y el permiso de lectura.
4. **NFR-13.** Mantener la consola manual 191, las cinco operaciones, el contrato 1.0.0 y las restricciones de la historia anterior. El arranque de AGCIA no cambia.

## Verificación y límites

Decodificar el QR de una terminal de ensayo con un lector independiente y probar las cinco operaciones con un proxy TLS efímero en loopback. Cubrir los rechazos de §22.3. Repetir la prueba manual de contrato. Documentar el formato para S4b, las comprobaciones que corresponden a Android y lo que falta verificar en la red privada. Quedan fuera la configuración de Tailscale, la publicación del servicio, la ejecución de Android y la prueba con un teléfono.
