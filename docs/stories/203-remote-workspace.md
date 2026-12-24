# 203 · Compartir el espacio de trabajo de Desktop

Como usuario quiero volver desde Android a las pestañas y terminales de mi PC y conservar el vínculo hasta que lo revoque. Referencias al [PRD](../remote-workspace-prd.md) y a la [arquitectura](../remote-workspace-architecture.md).

1. Añadir un modo explícito e independiente del piloto. QR de un solo uso y aprobación en ambos equipos, permisos visibles, sesión privada y vínculo persistente con baja local disponible sin red.
2. Exponer proyectos abiertos, destinos recientes o favoritos y el estado real de las terminales mediante identificadores opacos y operaciones autenticadas. Abrir una carpeta desde el flujo de Desktop.
3. Consultar árbol y archivos de texto dentro de las raíces abiertas. Capturar pantalla de terminal y escribir texto y teclas especiales en una PTY específica. No reenviar pulsaciones después de un corte.
4. Mantener el servicio independiente de la pestaña. Exigir prueba nueva al reconectar sin otro QR. Incluir pruebas de firmas, revocación, aislamiento, cambios de sesión y desconexión.
5. Dejar en la raíz un encargo completo de integración y validación para el agente Mobile. La comprobación física corresponde a una APK compatible y a una activación posterior del usuario.
