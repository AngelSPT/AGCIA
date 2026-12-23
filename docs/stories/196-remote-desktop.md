# 196 · AGCIA Remote desde la interfaz de Desktop

Como operador quiero emparejar mi teléfono con el proyecto WSL activo, comprobar sus permisos y retirar el acceso sin abrir una consola.

Referencias al [PRD §15](../prd.md) y la [arquitectura §26](../architecture.md).

1. **FR-141.** Abrir desde menú o paleta, identificar el proyecto y la distribución, elegir un Android conectado, permisos máximos y preparar el destino privado. Mostrar un QR compacto y de un uso únicamente a petición, con vencimiento y posibilidad de cancelar.
2. **FR-142.** Cotejar ID, proyecto, huellas y permisos antes del consentimiento local. Ver vínculo, actividad y caducidad. Revocar, rechazar o detener sin depender de terminales. Las decisiones de Codex siguen el contrato 194.
3. **NFR-17.** Apagado inicial sin trabajo de fondo. No cambiar otras rutas. Limitar al dispositivo elegido, comprobar el origen y cerrar ante fallo, caducidad o salida. Probar con procesos y tráfico de laboratorio, sin activar Tailscale ni acceder a dispositivos.
