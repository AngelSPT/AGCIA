# Story 185: Avisar solicitudes de comando de Codex (S353)

## Contexto

Codex CLI puede solicitar permiso para ejecutar un comando mediante un diálogo visible en la terminal. AGCIA debe hacer localizable esa solicitud incluso si su panel está en segundo plano, sin depender de `notify`.

## Historia

Como usuario de AGCIA, quiero recibir aviso cuando Codex solicite permiso para ejecutar un comando, para responder en el panel correcto.

## Criterios de aceptación

1. Con Codex validado como proceso en primer plano, detectar el diálogo estructurado visible, que incluye `Would you like to run the following command?`, la línea de comando, las opciones `Yes, proceed (y)` y `No, and tell Codex what to do differently (esc)`, y la instrucción de confirmar con Enter o cancelar con Esc.
2. Al detectar la solicitud, avisar aunque el panel esté en segundo plano y sin sondeo periódico. No generar falsos avisos cuando Codex no está validado en primer plano.
3. Representar el estado como `WaitingPermission` informativo. AGCIA no decide, no escribe teclas ni altera la respuesta; el usuario responde en la terminal del panel exacto.
4. Retirar estado y aviso asociado al desaparecer el diálogo o cerrarse el panel.
5. No incluir ni persistir el comando detectado en avisos, estado o registros. No leer ni modificar la configuración de Codex.

## Alcance técnico

La señal se obtiene de la rejilla visible de la terminal, no de una búsqueda en scrollback. La detección reconoce el diálogo como conjunto estructurado de texto y opciones, evitando depender de una sola frase. La identidad del proceso en primer plano es requisito previo. El aviso dirige al panel que originó la solicitud.

## Verificación

Reproducir con Codex CLI 0.179.0 en tmux y proveedor simulado. Cubrir panel activo y en segundo plano, presencia/ausencia del diálogo, desaparición/cierre y que AGCIA no responda ni registre la línea de comando.
