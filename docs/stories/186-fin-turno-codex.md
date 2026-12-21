# Historia 186 — Fin de turno interactivo de Codex (S354)

## Contexto

Codex CLI puede terminar una respuesta y quedar abierto esperando la próxima entrada. AGCIA debe retirar «Trabajando» de la fila de esa sesión aunque no llegue `notify`, usando evidencia visible y explícita de fin de turno.

## Historia

Como usuario de AGCIA, quiero que el panel muestre que Codex terminó su turno mientras espera mi entrada, para reconocer cuándo el proyecto ya no está trabajando.

## Criterios de aceptación

1. Con Codex CLI 0.179.0 validado en primer plano, la línea visible `Worked for …` junto al área de entrada interactiva cambia la fila `fg:codex:<sesión_tmux>` a `Done`, incluso con terminal en segundo plano y sin `notify`.
2. Si aparece la actividad explícita `Working (… • esc to interrupt)`, la fila vuelve a `Working` aunque siga visible un resumen `Worked for …` anterior.
3. La señal solo actualiza la fila asociada a la terminal de origen. Las filas alimentadas por hooks mantienen su estado y `WaitingPermission` prevalece.
4. La ausencia de actividad, una pausa en la salida o un acuse de cola no marcan `Done`. Los cambios se publican desde eventos de terminal sin sondeo adicional.
5. Al cerrar o sustituir la terminal, o perder la validación de Codex en primer plano, se descarta la observación y no quedan estados obsoletos. No se copia texto de terminal ni se modifica el ciclo de la cola.

## Verificación

Con Codex CLI 0.179.0 y un proveedor simulado, comprobar turnos completados y activos, una respuesta posterior que reactive `Working`, terminal en segundo plano, aislamiento por sesión, prioridad de permiso y limpieza al cerrar/reemplazar o invalidar el proceso.
