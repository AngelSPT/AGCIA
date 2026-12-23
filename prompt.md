# AGCIA Remote para Android — encargo para BMAD

Copia este archivo como `prompt.md` en una carpeta independiente y pide al agente «Lee prompt.md e inicia el ciclo BMAD completo de AGCIA Remote en esta carpeta». El resto del documento es el encargo. Es suficiente para arrancar sin acceso al repositorio de escritorio.

## Instrucción al agente

Trabaja en español. Verifica la raíz del proyecto y lee sus instrucciones locales y su estado si existen. Si estás en el repositorio de AGCIA Desktop (contiene `crates/agm-ui`), detente y pide la carpeta independiente. No modifiques otros repositorios, instalaciones o dispositivos. No copies configuraciones privadas, historiales, tokens ni datos de proyectos reales.

En la carpeta independiente, identifica la instalación de BMAD o su adaptación local AGF y sigue sus reglas de inicialización, fases, control de calidad y commits. Si falta, identifica el requisito y explica cómo habilitarlo sin sobrescribir trabajo previo. Usa Git local independiente. No publiques código, artefactos ni servicios. Avanza desde el análisis de producto y amenazas hasta la implementación y QA por historias. Registra las decisiones, supuestos, bloqueos y siguiente paso en PROJECT-STATE.md. Empieza por una entrega vertical ejecutable con datos sintéticos. La ausencia de un servicio real en el PC no bloquea el cliente.

## Objetivo y límites

Quiero salir de casa con mi Android, consultar varios proyectos, ver qué agente requiere mi atención, revisar resultados y enviar una instrucción a la sesión correcta sin manejar un escritorio completo con los dedos. Quiero instalar una APK nativa y evitar un despliegue web público, VPS, dominio propio o puertos entrantes abiertos en Internet. AnyDesk queda disponible para operaciones que exijan el escritorio.

AGCIA Desktop es una aplicación Rust/GPUI para Windows con proyectos y terminales en WSL2 y tmux. Gestiona sesiones de Codex CLI, Claude Code, Antigravity (agy), OpenCode y Gemini CLI, colas de instrucciones, estados, historial y revisión de Git. Los agentes y las herramientas se ejecutan en el PC. El desarrollo de aplicaciones con emuladores dentro de AGCIA Desktop es otro proyecto. Este repositorio contendrá el cliente Android, su contrato, pruebas y simulador.

**Dependencia externa pendiente.** No presupongas que existe una API remota en Desktop. Especifica en `docs/integracion-desktop.md` lo que necesitará el equipo de escritorio para implementar por separado un pequeño servicio local en Rust de activación voluntaria. AGCIA Desktop conservará la autoridad sobre proyectos, sesiones, permisos, colas y eventos. El móvil nunca accederá directamente a tmux, al helper de WSL, a ADB, al sistema de archivos del PC ni a un shell remoto. Documenta cómo validar ambos extremos cuando el servicio esté disponible.

## Diseño del producto

Propón Kotlin, Jetpack Compose, Material 3, navegación nativa, corrutinas y Flow, estado unidireccional y una interfaz de repositorio con implementaciones simulada y real. Justifica versiones compatibles de JDK, Gradle Wrapper, AGP, SDK y Android mínimo. Usa pocas dependencias y una arquitectura que permita probar la lógica sin emulador. Separa las variantes de demostración y uso real, con distintivo visible en la primera y sin sustitución silenciosa de datos reales por ficticios. Distribución inicial mediante APK instalable manualmente. Documenta firma, custodia externa de claves y actualización compatible.

Tras el emparejamiento y desbloqueo, diseña cinco vistas accesibles para uso con una mano, texto escalable, lector de pantalla, rotación y estados sin red, sin datos y de error.

| Vista | Flujo principal |
| --- | --- |
| Panel | Ordenar por atención pendiente, mostrar proyecto, agente, sesión, último evento y antigüedad. Distinguir trabajando, esperando respuesta, esperando permiso, terminado, error, desconocido y desconectado. |
| Conversaciones | Leer por páginas, revisar resultados y redactar. Mostrar PC, proyecto, agente y sesión antes de confirmar. Avisar si el turno cambió. Diferenciar recibida, en cola, entregada, finalizada, rechazada y entrega incierta. |
| Aprobaciones | Mostrar petición vigente, acción, comando completo, directorio, alcance, motivo, riesgo y vencimiento. Permitir aprobar una vez o denegar únicamente con soporte verificable. Ofrecer «Revisar en el PC» cuando falte. |
| Proyectos | Cambiar de proyecto, distinguir sesiones del mismo proveedor y consultar rama, archivos cambiados, diferencias, pruebas y registros permitidos bajo demanda y en solo lectura. |
| Actividad | Revisar eventos y resultados, filtrar por proyecto y abrir la sesión de origen. Mostrar la última sincronización y problemas de conexión. |

Incluye ajustes de conexión, bloqueo, privacidad, notificaciones y accesibilidad. Empieza con claro y oscuro. Considera después VS Code, Arcilla, Tierra, Man's Best Friend, DATA, Canciones de Teselia y MUSU con contraste verificado. Deja dictado voluntario, edición, terminal avanzada y acciones de desarrollo móvil para decisiones posteriores de seguridad y producto.

## Conexión privada y seguridad

- Propón Tailscale en el PC y Android. El servicio local escuchará en loopback y podrá exponerse por HTTPS privado mediante Tailscale Serve con acceso limitado a dispositivos autorizados. Excluye Funnel, publicación pública, HTTP en producción, certificados aceptados a ciegas y redirecciones a otros hosts. Documenta el coste operativo, la dependencia de la red privada y cómo retirar el acceso. El PC debe estar despierto, AGCIA abierto y el servicio habilitado.
- Exige autenticación de aplicación además de la red privada. Diseña un alta con QR efímero de un solo uso, verificación del destino, confirmación humana en el PC y vínculo a la clave del dispositivo. Nunca incluyas credenciales persistentes en el QR. Prevé permisos por proyecto, lectura por defecto, consentimiento separado para enviar instrucciones y para resolver peticiones, sesiones breves, rotación, revocación y límites de frecuencia en el servidor. Aplica mínimo privilegio también a los agentes.
- Protege claves con Android Keystore y exige biometría o credencial del dispositivo para desbloquear y confirmar acciones sensibles. Define bloqueo por inactividad, reglas de copia de seguridad y borrado local al desvincular. Evita persistir conversaciones, diferencias o comandos. No registres secretos, cuerpos de mensajes, rutas privadas ni contenido sensible en telemetría, notificaciones o informes de fallos. Trata texto, enlaces y diferencias como entradas no confiables.
- Mantén una auditoría mínima de identificadores, momento, autorización y resultado en el PC. Modela pérdida del teléfono, QR reutilizado, suplantación, repetición, red interrumpida, sesión sustituida, respuestas concurrentes y filtraciones. Usa protocolos y bibliotecas mantenidos. Somete el diseño a revisión antes de habilitar escrituras reales.

## Contrato mínimo propuesto

Entrega un contrato versionado legible por máquina, esquemas de eventos, ejemplos sintéticos y pruebas de compatibilidad. Propón HTTPS para consultas y acciones y un flujo de eventos reanudable para cambios. Negocia versión y capacidades por proveedor y sesión. Acuerda con Desktop las operaciones de alta, renovación, revocación, instantánea, proyectos, sesiones, historial, cambios Git, instrucciones, estado de entrega, peticiones pendientes, decisiones y eventos. Define errores, límites, paginación y marcas de tiempo. Estos nombres y formatos son propuestas.

1. Vincula cada destino a identificadores opacos de PC, proyecto, sesión, generación de panel, proveedor y turno. El servidor vuelve a validar identidad, permisos y destino al entregar. Impide que una terminal reutilizada reciba una instrucción anterior.
2. Obtén una instantánea con cursor y aplica eventos ordenados con secuencia, identificador único y hora. Elimina duplicados, recupera lagunas y renueva la instantánea cuando caduque el cursor. Un silencio o una cadena de texto en pantalla no confirman fin de turno. Invalida controles al perder vigencia y reconecta con espera creciente y variación aleatoria.
3. Usa una clave de idempotencia por envío y un recibo consultable. Si se pierde la respuesta, consulta el resultado antes de ofrecer una acción nueva. Evita reenviar escrituras al reconectar. Conserva solo borradores explícitos y vuelve a confirmar el destino.
4. Cada aprobación exige una solicitud estructurada del proveedor, vinculada a la sesión, hilo, turno, elemento, petición, contenido y caducidad. El servidor resuelve atómicamente una sola vez y propaga la resolución local o remota. Rechaza decisiones tardías, repetidas o si cambió el comando. Para Codex estudia App Server y confirma las capacidades de la versión real. Una alerta visual en una CLI solo permite avisar. Prohíbe inferir permisos por OCR, pulsar teclas, autorizar automáticamente o conceder permisos globales.
5. En primer plano prioriza eventos y lecturas parciales. En segundo plano evita sondeo continuo y conexiones permanentes por defecto. Explica las limitaciones con ahorro de batería. Mantén un modo sin infraestructura adicional con puesta al día al volver. Evalúa avisos push genéricos voluntarios por separado, sin información privada y con permiso de Android. Abrir un aviso exige desbloquear y refrescar.

## Entregas y pruebas de aceptación

- **PM y UX**. Produce PRD, escenarios, flujos, requisitos medibles, prioridades y matriz de capacidades. Identifica lo que exige cambios del PC. El primer recorrido muestra dos proyectos, dos sesiones Codex distintas y otro proveedor.
- **Arquitectura**. Documenta límites de confianza, amenazas, estados, contratos, persistencia, compatibilidad y presupuesto de memoria, batería, tráfico y latencia. Incluye simulador local determinista, sin credenciales reales, con fallos reproducibles.
- **Historias e implementación**. Divide en cortes verificables. Empieza con APK de demostración, panel y detalle de sesión. Continúa con sincronización y reconexión, revisión de Git, emparejamiento y lectura real cuando exista servidor, envío fiable, aprobaciones compatibles y avisos. Desarrolla y prueba las rutas simuladas de forma independiente. Mantén cerradas las capacidades reales que carezcan de respaldo.
- **QA por historia**. Contrasta PRD y arquitectura. Ejecuta compilación limpia, lint, pruebas unitarias, de contrato e interfaz según corresponda. Comprueba red caída durante envío, respuesta duplicada, eventos desordenados, reinicio del proceso, PC dormido, VPN ausente, clave revocada, petición resuelta en el PC, sesión reciclada y proveedor sin aprobaciones. Verifica que jamás se envíe al destino equivocado y que el panel salga de «trabajando» al recibir el evento terminal.
- **Validación final**. Prueba en emulador y, con autorización, teléfono real por datos móviles fuera del wifi del PC. Mide latencia, batería y tráfico en reposo y bajo carga. Separa resultados medidos, simulados y pendientes. Entrega README en español con configuración desde cero, comandos reproducibles, APK de prueba, guía de uso, diagnóstico y revocación. No declares lista la conexión real hasta validarla extremo a extremo con Desktop.

Consulta como referencias [Tailscale para Android](https://tailscale.com/docs/install/android), [Serve](https://tailscale.com/docs/features/tailscale-serve), [Android Keystore](https://developer.android.com/privacy-and-security/keystore), [Compose](https://developer.android.com/develop/ui/compose) y [Codex App Server](https://developers.openai.com/codex/app-server/). Verifica versiones antes de fijar dependencias.
