# Historia 190 — Iniciar un AVD, compilar y probar

Como desarrollador, quiero iniciar el perfil virtual que elija y ejecutar una compilación o pruebas unitarias sin interrumpir mis agentes.

## Alcance y dependencias

Depende del panel y del motor de la [189](189-android-diagnostico.md). Ampliarlos según el [PRD §9](../prd.md) y la [arquitectura §§20.2–20.4](../architecture.md). Quedan fuera la instalación y ejecución de la APK, detener emuladores, Logcat y las pruebas instrumentadas.

## Criterios de aceptación

1. **FR-127 y FR-128.** Mostrar el plan de la acción elegida y pedir confirmación. Cancelar, cerrar, cambiar de pestaña o perder el destino anula el plan. Antes de lanzar, revalidar sesión, raíz, generación y requisitos de la acción. Mantener separados los argumentos y evitar interpolar datos en órdenes.
2. **FR-127, S356.** Confirmar el nombre de un AVD existente. Comprobar aceleración y perfiles activos en Windows. Si falta aceleración, explicar el motivo y cómo revisarla. Reservar un solo arranque en toda la aplicación y evitar duplicados incluso al reabrir. Abrir el emulador externo con gráficos automáticos y Quick Boot cuando proceda. Cerrar el panel conserva el emulador y los demás dispositivos.
3. **FR-127.** Distinguir solicitud de inicio y espera. Mostrar «Android listo» solo si la misma serie ADB corresponde al nombre elegido mediante `emu avd name`, figura como `device` y devuelve `1` en `sys.boot_completed`. Acotar la espera, explicar errores y permitir comprobar de nuevo y reintentar sin duplicar procesos.
4. **FR-128, S355.** Ofrecer «Compilar debug» (`assembleDebug`) y «Pruebas unitarias» (`testDebugUnitTest`) incluso sin ADB ni dispositivo. Mostrar carpeta, entorno, comando exacto y advertencia sobre ejecución de código del proyecto. Ejecutar la tarea fija desde la raíz con `.\gradlew.bat` en Windows o `./gradlew` en la distribución WSL correspondiente. Si se usa `cmd.exe`, desactivar AutoRun.
5. **FR-128, NFR-11.** Ejecutar Gradle en un proceso independiente con salida visible por proyecto. Conservar el resultado y el final acotado de ambas salidas al volver al panel. Mantener la edición y las sesiones disponibles sin enviarles teclas ni añadir sondeos en reposo.

## Verificación

Simular doble inicio, dos series con distinto avance, falta de aceleración, espera vencida, reintento, cancelación y cambio de proyecto antes de confirmar. En Windows y WSL probar rutas con espacios y metacaracteres, wrapper ausente o sin permisos, fallo de Gradle y recuperación de la salida correcta.

Para S357 comparar diez recompilaciones con cambios equivalentes por modalidad, desde la confirmación hasta el fin de Gradle, en AGCIA y por ejecución directa con el mismo proyecto, entorno, JDK, variante y cachés. Registrar mediana, peor caso, respuesta al escribir y sobrecoste mediano (objetivo ≤ 5 %). Medir aparte tres arranques en frío y el consumo de CPU, GPU y memoria. Documentar las mediciones pendientes y el entorno que falte.
