# 199 · Ejecutar el proyecto Android

Como desarrollador quiero seguir editando con mis agentes mientras compilo, instalo y abro una variante en el destino que elegí. Referencias al PRD §18 y a la arquitectura §29.

1. Entrada desde el menú y la paleta al panel del proyecto. Conservar la selección al actualizar si todavía es válida. Invalidar confirmaciones de otra sesión.
2. Enumerar módulos y variantes de salidas Gradle, incluidas las de WSL. Permitir compilar desde cero. Identificar la APK por ruta y variante. Ante varios candidatos no elegir el primero en silencio.
3. Elegir un único destino, reconfirmar el plan, validar la salida y usar ADB para instalar, abrir o compilar y ejecutar. No degradar versiones ni desinstalar. Conservar errores accionables.
4. Consultar Logcat de la aplicación en vivo con límite, filtro y parada. Mantener agentes y terminales independientes.
5. Probar rutas difíciles, cambios de proyecto, APK obsoleta, destino no autorizado y errores con herramientas aisladas. Documentar el flujo.
