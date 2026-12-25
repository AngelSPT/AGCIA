# Monitor de agentes interactivo · Historia 206

FR-167 · NFR-26

## Objetivo

Desde el Monitor quiero poder dar instrucciones a Codex y trabajar en los demás agentes abiertos sin saltar a otra pestaña. Necesito saber qué proyecto y terminal recibirán mi texto, y elegir las terminales visibles.

## Criterios de aceptación

1. Pulsar una terminal la activa en su propia celda. El usuario puede escribir, pegar, usar flechas, enviar instrucciones con Intro y utilizar Esc en la interfaz del agente. El Monitor permanece abierto y el proyecto activo no cambia.
2. Solo una celda recibe entrada. Se distingue visualmente y cede el foco al elegir otra. Las demás siguen mostrando su salida en vivo. Volver al Panel sigue disponible con un botón.
3. Cada cabecera y cada entrada del listado identifican proyecto, agente y terminal. Se pueden distinguir nombres repetidos.
4. Un botón de ojo en cada celda permite ocultarla. Un listado plegable a la derecha incluye todas las terminales elegibles y permite alternar su visibilidad. El mosaico se reajusta automáticamente, incluso si todas quedan ocultas.
5. Ocultar la terminal seleccionada retira el foco. Restaurarla no envía texto ni activa otra sesión. Cerrar o reiniciar una terminal no transfiere la selección ni la ocultación a la siguiente.

## NFR-26

Se reutilizan las terminales existentes. No se inician ni se cierran procesos al cambiar la visibilidad. Las vistas pasivas y la pausa del monitor mantienen los límites de la historia 205.

## Supuestos del PM

- **S206.1** El listado derecho es plegable y distingue entre visibles y ocultas.
- **S206.2** La celda elegida monta la terminal original en el mosaico y adapta sus dimensiones al espacio disponible.
- **S206.3** Solo una terminal recibe entrada. Con foco en ella, M y Esc pertenecen a la terminal. Sin foco conservan la navegación del Monitor.
- **S206.4** Las ocultaciones se recuerdan al salir y volver al Monitor mientras la terminal siga en la misma ventana. No se escriben preferencias en disco.
