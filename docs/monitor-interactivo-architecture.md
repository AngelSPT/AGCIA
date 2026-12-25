# Monitor de agentes interactivo · Historia 206

## Identidad y visibilidad

La ventana guarda en memoria las identidades ocultas y el estado del listado plegable. Cada `Source` combina la entidad del `TermView` y la generación de la PTY. Al construir el listado se podan las identidades que ya no están vivas. Una caída temporal de la consulta de procesos en primer plano conserva las preferencias de terminales vivas. La selección interactiva solo existe mientras está abierto el Monitor e incluye el agente detectado.

Las entradas siguen el orden de las pestañas y los paneles. La lista derecha incluye visibles y ocultas. Cada fila y cada cabecera muestran proyecto, terminal y agente. Las etiquetas repetidas llevan un prefijo numérico y la ruta completa aparece al pasar el puntero. El mosaico se calcula con las entradas visibles y el ancho libre.

## Entrada local y foco

Un clic en una vista pasiva valida el agente y la identidad de la terminal, le da el foco y monta el mismo `TermView` dentro de su celda. El lienzo interactivo adapta la PTY al tamaño disponible igual que al cambiar una división de proyecto. El panel del proyecto no se pinta simultáneamente. La pestaña de fondo y su distribución se conservan.

La captura de teclado del Panel deja pasar las teclas al terminal enfocado, incluidas M, Intro y Esc. La entrada de texto sigue el controlador habitual de GPUI, con composición IME, pegado y confirmaciones. Las acciones de visibilidad conservan el foco salvo si se oculta la terminal activa. En ese caso vuelve al contenedor. Recuperar una entrada no la selecciona. El botón Panel cierra el monitor.

## Ciclo de vida · NFR-26

Solo hay una celda interactiva. Las demás usan las vistas pasivas de la historia 205 con actualización agrupada. Las ocultas no mantienen vistas ni suscripciones de dibujo. El monitor mantiene una consulta por lote y cancela el refresco al ocultarse la ventana o salir del monitor. Ninguna acción de visibilidad inicia o cierra una PTY ni modifica la configuración guardada.
