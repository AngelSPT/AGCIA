# 181 — Abrir ruta desde terminal

Implementar `agcia <ruta>` para abrir carpetas como proyectos y archivos en el editor de su proyecto abierto más cercano o padre.

[PRD §2l](../prd.md) · FR-121 · Dependencia: —

## Criterios de aceptación

- Funciona invocado desde Windows y WSL; preserva argv, espacios y el directorio del invocador al resolver rutas relativas.
- Una carpeta abre o enfoca su proyecto. Un archivo abre en el editor del proyecto abierto más cercano o padre.
- Ruta inexistente o no válida produce un error y no crea pestaña ni altera trabajo existente.
- Una sola instancia de AGCIA procesa solicitudes y persiste el estado; solicitudes nuevas enfocan la instancia activa sin segundo escritor.
- Abrir rutas conserva el trabajo ya abierto y enfoca la vista correspondiente.

**Prueba focalizada** · Casos Windows/WSL para archivo y carpeta, rutas relativas con espacios, inexistentes, trabajo sin guardar y reenvío a instancia activa; comprobar estado/argv y que no haya dos escritores.
