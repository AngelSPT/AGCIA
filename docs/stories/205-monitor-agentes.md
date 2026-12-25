# 205 · Monitor de agentes

Desde el Panel quiero ver simultáneamente las terminales de agentes CLI de todos los proyectos abiertos. Se aplican [FR-166 y NFR-25](../monitor-agentes-prd.md) y la [arquitectura](../monitor-agentes-architecture.md).

- El acceso al monitor está disponible incluso con el Panel vacío. Volver o Esc restablece el Panel. Un clic en una vista lleva al panel exacto si sigue vivo.
- El mosaico ocupa el área de trabajo y distribuye las sesiones según el espacio disponible, sin filas de archivos ni listas de terminales. Se distingue proyecto, agente y terminal. Mostrar un estado vacío e incorporar altas y bajas sin reabrir la vista.
- Mostrar la salida real de las PTY existentes sin alterar dimensiones, selección, foco ni historial. Ninguna entrada desde el monitor se dirige al proceso.
- Incluir CLI reconocidos tanto en paneles dedicados como en consolas identificadas, sin duplicar sesiones por eventos. Excluir shells normales, sesiones terminadas y externas sin terminal asociada.
- Probar selección, detección, geometría, renderizado de solo lectura y cese del refresco. Comprobar la compilación de Windows.
