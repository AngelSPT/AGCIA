# AGCIA desde el móvil y desarrollo Android

Informe de opciones · 22 de diciembre de 2026

**Recomendación.** Para trabajar a distancia, empezaría con un [panel web instalable](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable) desde el navegador de Android, accesible por una red privada. Mantendría AnyDesk para el escritorio completo. Para desarrollar aplicaciones Android, aprovecharía el emulador acelerado que ya está instalado en Windows y lo controlaría desde AGCIA bajo demanda.

Son dos decisiones independientes. Ninguna requiere que el teléfono ejecute los proyectos. Este informe no inicia un ciclo BMAD, añade servicios de red ni instala herramientas.

## 1. Revisar y dirigir los agentes desde Android

### Qué cambiaría en el trabajo diario

Imagina que sales de casa con tres proyectos abiertos. Desde el teléfono verías primero los que requieren atención, el último mensaje de cada agente y la hora de la última actualización. Al tocar un proyecto, podrías consultar el cambio de Git, leer el resultado de las pruebas y escribir «corrige el segundo fallo y vuelve a probar». Antes de enviarlo verías el nombre del proyecto, el agente y la sesión de destino. La aplicación confirmaría si AGCIA recibió la instrucción y si llegó a entregarla.

Si Codex pidiera ejecutar un comando, el móvil mostraría la solicitud pendiente. Una aprobación requeriría identificar de forma inequívoca la petición original. Si solo se detectó visualmente el diálogo en la terminal, se ofrecería revisar la sesión desde el PC o por AnyDesk.

### Opciones

| Opción | Qué resuelve | Coste y límites |
| --- | --- | --- |
| Seguir con AnyDesk | Acceso inmediato a todos los programas, ventanas y diálogos | Sin desarrollo. Manejar un escritorio y leer código en pantalla pequeña sigue siendo incómodo. |
| Usar el cliente móvil de cada proveedor | Conversación y permisos cuando la integración oficial lo admita | Poco esfuerzo. Conviene probar una sesión real. El acceso móvil de [Codex](https://developers.openai.com/blog/mastering-codex-remote-for-engineering) por sí solo no garantiza que se pueda retomar cualquier CLI abierta en tmux ni ver los otros agentes. |
| **Aplicación web instalable (PWA) y red privada** | Un único panel adaptado al móvil, sesiones, resultados, diferencias y envío de instrucciones | Esfuerzo medio. Requiere un pequeño servicio en el PC y conectar ambos equipos a la red privada. Es la opción que probaría primero. |
| Aplicación nativa Android en Kotlin y Compose | El mismo panel con integración de avisos, biometría y navegación propia de Android | Esfuerzo mayor. Necesita la misma interfaz de comunicación en el PC, distribución de la aplicación y mantenimiento adicional. Merece la pena si las pruebas revelan carencias de la PWA. |
| Servicio público de intermediación | Acceso para más usuarios sin pedirles configurar una red privada | Esfuerzo y coste operativo altos. Hay que gestionar cuentas, dispositivos, abuso y disponibilidad. Lo reservaría para una distribución multiusuario. |

### Cómo funcionaría la opción recomendada

1. **Conexión privada.** El teléfono y Windows se unen a la misma red privada. [Tailscale para Android](https://tailscale.com/docs/install/android) y [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve) permiten plantear un acceso HTTPS al servicio local desde esa red. Limitaría la política al usuario y dispositivos autorizados y al puerto del panel, con denegación del resto. No abriría puertos públicos ni publicaría tmux, ADB o el ayudante de WSL.
2. **Una sola autoridad para la sesión.** AGCIA conservaría el control del estado. El servicio auxiliar consultaría una interfaz local restringida. [El Panel](../../crates/agm-core/src/panel_driver.rs), [las colas](../../crates/agm-core/src/promptq.rs) y [la revisión Git](../../crates/agm-core/src/gitreview.rs) ya separan parte de esa lógica de la ventana. Habría que definir qué datos exponer y evitar enviar archivos completos, rutas privadas y registros por defecto.
3. **Poco tráfico en reposo.** Una instantánea inicial y actualizaciones de estado por eventos. Texto y diferencias por fragmentos al abrirlos. Si se interrumpe la conexión, mostrar la hora del último dato y deshabilitar acciones hasta obtener un estado reciente. Si Windows duerme, se apaga o cierra AGCIA, la primera versión quedaría desconectada aunque tmux conserve alguna sesión.
4. **Control desde el PC.** Activación voluntaria, emparejamiento de un solo uso confirmado en el PC, sesiones revocables, inicio de sesión independiente, caducidad, límites de solicitudes y registro de acciones sin copiar los mensajes. Comprobar permisos, origen y destino en cada escritura. Empezar en modo de solo lectura. Una instrucción a un agente con herramientas también puede producir cambios importantes.
5. **Envío fiable.** Identificador único por instrucción, comprobación de proyecto, sesión y turno justo antes de entregarla y rechazo de duplicados. Diferenciar entre recibida, en cola, entregada y terminada. Si el proyecto se cerró o se reutilizó una terminal, exigir elegir otra vez. Nunca reintentar una aprobación caducada.
6. **Avisos opcionales.** Probar el comportamiento con la pantalla apagada y el ahorro de batería activo. La [API Push](https://developer.mozilla.org/en-US/docs/Web/API/Push_API) utiliza un servicio de notificaciones y un trabajador en segundo plano. Para evitar exponer código o comandos, el aviso solo indicaría que hay actividad pendiente. Los detalles se consultarían tras desbloquear y conectar el móvil.

**Aprobaciones de Codex.** El [protocolo de Codex App Server](https://developers.openai.com/codex/app-server/) identifica solicitudes de ejecución y de cambios de archivo por turno y elemento. Para sesiones administradas por esa vía sería posible presentar el comando, el directorio y el motivo, solicitar confirmación explícita y descartar una respuesta tardía o ya resuelta en el PC. Habría que validar la versión instalada, el alcance de cada permiso y el control compartido con la interfaz local. Las sesiones CLI actuales usan tmux. Detectar «Esperando permiso» o «Terminado» en pantalla no acredita la identidad de una petición ni autoriza a enviar teclas.

### Prueba de decisión propuesta

Probaría primero el panel en el teléfono real por datos móviles, fuera del wifi de casa. Abriría dos sesiones de Codex en el mismo proyecto, una segunda carpeta y otro proveedor. Comprobaría que el destino nunca se confunda, que una desconexión no duplique mensajes, que el teléfono revocado pierda acceso y que una aprobación atendida en Windows desaparezca en Android. Mediría tiempo de actualización, tráfico en reposo y consumo de batería. Si solo se necesita revisar y dirigir agentes, el panel resolvería gran parte del uso diario. Para interactuar con otras aplicaciones se conservaría AnyDesk.

## 2. Desarrollar aplicaciones Android en AGCIA

### Comprobaciones en el equipo actual

| Componente | Observado | Qué falta validar |
| --- | --- | --- |
| CPU, memoria y vídeo | Intel Core 9 270H, 31,7 GB de RAM visibles en Windows, Intel Graphics y RTX 5070 Laptop | Consumo simultáneo de WSL, agentes, Gradle y emulador bajo una carga real. |
| Virtualización | Hipervisor activo. `emulator -accel-check` devolvió código 0 y WHPX utilizable. | Arranque, aceleración gráfica efectiva y tiempo hasta que Android esté listo. |
| SDK | Android SDK en Windows, plataforma `android-36.1`, Build Tools 36.0.0, 36.1.0 y 37.0.0, ADB 37.0.0 y un dispositivo virtual registrado | ABI e imagen del dispositivo seleccionado, componentes y licencias que pida cada proyecto. |
| Java y Gradle | Hay un runtime de Android Studio. En la consola consultada se encontró ADB en el PATH, pero no Java, Gradle ni el emulador. | Comprobar el JDK exigido por el proyecto, su Gradle Wrapper y la ruta del SDK. Evitar depender del PATH global. |

La máquina tiene una base adecuada para probar un dispositivo a la vez. Google documenta [los requisitos de Android Studio y el emulador](https://developer.android.com/studio/install) y [la aceleración mediante WHPX y GPU](https://developer.android.com/studio/run/emulator-acceleration). El diagnóstico se limitó a consultar la configuración. Quedan pendientes el arranque del dispositivo, la compilación de una APK y la medición de FPS. La presencia de la GPU dedicada tampoco prueba que Android Emulator la esté utilizando.

### Alternativas de integración

| Alcance | Qué permitiría | Recomendación |
| --- | --- | --- |
| Tareas y herramientas externas | Compilar, ejecutar pruebas y leer registros desde terminales del proyecto | Primer ensayo de menor esfuerzo. AGCIA ya admite [tareas por proyecto](../manual-usuario.md#tareas-por-proyecto) con confirmación. Revisar siempre el wrapper de repositorios desconocidos. |
| **Controles de Android con emulador externo** | Elegir dispositivo, iniciar o detener un AVD, compilar, instalar, ejecutar, detener la aplicación y filtrar Logcat | Mejor equilibrio. AGCIA coordina los procesos y Android Emulator mantiene su propia ventana acelerada. |
| Vista integrada de pantalla | Ver el dispositivo junto al código e interactuar con él | Evaluar después. Capturar, transportar y dibujar los fotogramas puede aumentar uso de GPU, latencia y batería. Una vista oculta debería suspenderse. |
| Teléfono físico | Probar cámaras, sensores, permisos y comportamiento real con ADB | Alternativa para ahorrar RAM y detectar diferencias de hardware. Usar USB o depuración inalámbrica emparejada en una red de confianza. |
| Herramientas avanzadas de Android Studio | Perfilado, depuración, inspección de layouts y gestión de imágenes | Mantenerlas disponibles para tareas especializadas. Implementarlas en AGCIA tendría un coste independiente. |

### Cómo priorizaría el rendimiento

- **Mantener juntas herramientas y fuentes.** Para un proyecto Android nativo nuevo probaría primero un clon en NTFS, JDK y Gradle Wrapper de Windows, SDK y emulador en Windows. Si el proyecto vive en Linux, compararía el wrapper, JDK y SDK de Linux en el sistema de archivos de WSL, con el emulador en Windows y entrega explícita del APK a ADB de Windows. Evitaría compartir un único SDK entre ambos sistemas. [Microsoft recomienda mantener los archivos junto al sistema que ejecuta las herramientas](https://learn.microsoft.com/en-us/windows/wsl/filesystems).
- **Un único destino activo.** Enumerar [los dispositivos virtuales](https://developer.android.com/studio/run/emulator-commandline) bajo demanda y comprobar si hay uno iniciado. Probar [Quick Boot](https://developer.android.com/studio/run/emulator-snapshots) cuando la imagen admita una instantánea y conservar el arranque en frío para pruebas limpias. Esperar a que el sistema termine de arrancar. Seleccionar por número de serie con [ADB](https://developer.android.com/tools/adb) y distinguir desconectado, sin autorización y disponible. Detener solo los procesos iniciados por AGCIA y solo cuando se solicite.
- **Compilar lo necesario.** Detectar `settings.gradle(.kts)`, módulos, variantes y [Gradle Wrapper](https://developer.android.com/build/building-cmdline). Reutilizar el daemon y probar la [caché de configuración](https://developer.android.com/build/optimize-your-build) si el proyecto es compatible. Separar compilación, instalación y lanzamiento para poder medir cada paso. Limitar el historial de Logcat y leerlo fuera del hilo de dibujo de AGCIA.
- **Pagar el coste solo al usarlo.** Ningún emulador, servidor nuevo, sondeo periódico ni análisis de SDK al abrir un repositorio ajeno a Android. Para Flutter y React Native reutilizaría el selector de dispositivos y ADB, con tareas separadas para sus propios SDK, recarga y servidor de desarrollo. La compatibilidad debe comprobarse por proyecto.

### Qué medir antes de decidir

Usaría el mismo proyecto, versión del JDK, variante de depuración e imagen del emulador en cada comparación. Mediría tres arranques en frío y diez iteraciones después de un cambio pequeño, primero con las herramientas externas y luego con AGCIA. Registraría mediana y peor caso de compilación, instalación, arranque, memoria, CPU, GPU y latencia al escribir y cambiar de pestaña. Repetiría con WSL y dos agentes trabajando y con el teléfono físico.

Como objetivo inicial, aceptaría la integración si no añade procesos en reposo, no bloquea el editor durante la compilación y el tiempo mediano de la iteración habitual no aumenta más de un 5 % frente a ejecutar el mismo flujo fuera de AGCIA. El 5 % es un criterio propuesto, no una medición. Solo estudiaría integrar la pantalla si el uso diario lo justifica y los resultados siguen dentro del presupuesto.
