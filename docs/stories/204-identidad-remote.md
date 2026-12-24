# 204 · Mantener la selección de Android al cambiar paneles en Desktop

Corrección de [FR-162, FR-163 y FR-164](../remote-workspace-prd.md) conforme a la [arquitectura de Remote](../remote-workspace-architecture.md), secciones 3–5. Android 1.0.0 identifica el proyecto y la terminal por sus ID del catálogo y borra la selección si desaparecen.

1. Al cerrar el panel principal de una pestaña con más terminales, mantener el ID del proyecto y los de las terminales supervivientes. También al cambiar el foco o el orden de las pestañas. Una consulta al ID cerrado se rechaza y nunca se redirige al nuevo panel principal.
2. Conservar el orden de la lista de terminales de Desktop y sus etiquetas. No añadir campos al protocolo v2 que el cliente comprueba de forma estricta.
3. Reabrir una pestaña, sustituir una PTY o reconectar no debe reactivar identificadores caducados. Cubrir con pruebas los casos de cierre, promoción, reutilización y orden.
4. Contrastar los formatos y las evidencias de la APK con Desktop. Usar solo laboratorio, sin modificar Android, la instalación ni Tailscale.
