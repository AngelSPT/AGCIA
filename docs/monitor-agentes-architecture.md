# Arquitectura del monitor de agentes CLI · Historia 205

## Vista e identidad

El monitor es una sección temporal del Panel en `WorkspaceView`. Recorre los proyectos abiertos y los paneles de cada uno en el orden de su disposición. Cada terminal se identifica por el `EntityId` del `TermView` y la generación de su PTY. Así, una consulta retrasada no se aplica a una terminal reiniciada. Al hacer clic se vuelve a comprobar la identidad, la generación, el agente y la vigencia de la terminal antes de enfocar el panel original.

El monitor combina el tipo de panel dedicado (`PaneKind`) con el ejecutable en primer plano que reporta tmux. Las consolas normales, los procesos terminados y las sesiones externas sin terminal asociada quedan fuera. Un permiso pendiente o un turno terminado no interrumpen la vista de un agente vivo.

## Mosaico de solo lectura

El espacio se reparte en filas equilibradas según el tamaño de la ventana y la cantidad de sesiones. Cada miniatura usa un lienzo de GPUI con `rows::build_row` y `paint::shape_run`. Lee la pantalla actual, conserva la posición de desplazamiento del original y libera el bloqueo antes de componer y pintar el texto. No monta un segundo terminal interactivo, no cambia las dimensiones de la PTY ni consume los cambios pendientes de dibujo del original. El tamaño de letra baja hasta el 72 % antes de recortar la imagen. Si el cursor es visible se mantiene dentro del recorte.

## Rendimiento y ciclo de vida · NFR-25

La referencia de carga es de 32 paneles por pestaña. Una consulta en segundo plano con `cfg.fg` cubre todos los proyectos cada tres segundos a partir del fin de la consulta anterior. La detección reutiliza el acceso de Desktop a tmux. No inicia agentes ni incorpora servicios, cambios de protocolo o almacenamiento de historial.

Cada miniatura agrupa avisos de salida durante 100 ms y GPUI reutiliza las demás. El monitor libera las suscripciones y cancela su tarea de consulta al ocultarse la ventana. Al volver a verla se actualiza el conjunto de terminales. Salir al Panel, cambiar de pestaña o abrir una vista que sustituye al Panel descarta el monitor completo.
