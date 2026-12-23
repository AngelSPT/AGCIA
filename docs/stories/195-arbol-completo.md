# 195 · Recargar el árbol sin ocultar archivos por las reglas de Git

Como usuario quiero ver las carpetas y los archivos locales aunque Git los ignore, incluso si los crea otro programa mientras trabajo.

## Criterios

1. **FR-139.** El listado inicial, los cambios incrementales y F5 muestran las rutas ignoradas por Git en todos los proyectos. Una configuración antigua con `hide_ignored=true` deja de ocultarlas. Retirar el control obsoleto. Mantener la búsqueda por nombre del árbol y los patrones de AGCIA.
2. **FR-140.** Detectar altas, renombrados y bajas en carpetas ignoradas, tanto preexistentes como nuevas. Cambiar las reglas de Git solo cambia las marcas.
3. **NFR-16.** Compartir el criterio entre Windows y WSL, conservar el tope de vigilancia, evitar seguir enlaces y excluir `.git`. No modificar el proyecto afectado ni el comportamiento de Git o de la búsqueda de contenido.

Comprobar con datos sintéticos y una comparación de solo lectura en el proyecto afectado. Referencias en [PRD §14](../prd.md) y [arquitectura §25](../architecture.md).
