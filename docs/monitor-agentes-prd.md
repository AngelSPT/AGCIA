# PRD — Monitor global de agentes CLI (historia 205)

FR-166 · NFR-25

El objetivo es ofrecer una vista única para observar simultáneamente las sesiones activas de agentes CLI de IA, sin navegar entre proyectos.

## Alcance funcional

Una sección dentro del Panel ocupa el área principal completa. Muestra las terminales de sesiones activas distribuidas en una cuadrícula que se adapta a la cantidad visible. No presenta árbol de archivos ni lista de terminales aparte. Cada terminal conserva el aspecto y la salida en vivo del panel original. Un clic en una terminal lleva al proyecto y panel de origen.

Se incluyen sesiones de agentes CLI reconocidos que sigan vivas, también mientras esperan respuesta o aprobación. La vista es de solo lectura. No envía teclas, no responde solicitudes ni cambia procesos. Debe ofrecer una salida sencilla para volver a la vista anterior.

## Criterios de aceptación

1. Abrir Monitor muestra en una sola vista todas las sesiones elegibles activas de todos los proyectos conocidos, incluidas las que esperan interacción. No requiere cambiar de proyecto.
2. La distribución usa el área disponible y se adapta al número de sesiones. Cada terminal muestra salida actualizada y permanece legible al cambiar el tamaño de ventana.
3. No aparecen árbol de archivos ni listado de terminales en la vista.
4. La vista no permite escribir ni responder solicitudes, ni altera la sesión o el proceso monitoreado.
5. Clic en una terminal enfoca su proyecto/panel original. Una acción visible permite salir del monitor y volver a la vista anterior.
6. Solo se muestran sesiones vivas durante la ventana actual. No se incluyen historial, terminales bash sin agente CLI ni sesiones ya terminadas.

## NFR-25

El monitor presenta las sesiones activas disponibles con actualización en vivo y sin bloquear la interacción normal de la aplicación. La consulta y el refresco no deben iniciar ni modificar procesos de agentes. El cierre del monitor debe detener su trabajo de refresco. El presupuesto de rendimiento se detalla en la [arquitectura](monitor-agentes-architecture.md).

## Supuestos del PM

- **S205.1** Una sesión está activa mientras su proceso CLI siga vivo. Incluye estados de trabajo, espera de respuesta y aprobación pendiente.
- **S205.2** La elegibilidad se basa en los adaptadores y señales de estado existentes. Una sesión externa que no se pueda asociar a proyecto/panel se omite y no se inventa una terminal.
- **S205.3** «Ocupar la interfaz completa» significa reemplazar el contenido central por la cuadrícula, manteniendo los controles globales mínimos necesarios para salir.
- **S205.4** El clic enfoca la instancia original. No crea una sesión ni cambia el estado del agente.
- **S205.5** No se guardan historial ni preferencias de distribución. Al abrir se calcula la cuadrícula según el tamaño y la cantidad actual.
