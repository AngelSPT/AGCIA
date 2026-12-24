# PRD · AGCIA Remote Workspace

**Historia:** 203 · **Feature:** espacio remoto de Desktop desde Android
**Alcance:** requisitos Desktop y contrato/encargo para el agente Android. Esta historia no habilita acceso remoto real en el entorno del usuario.

## Objetivo

Conectar Android con AGCIA Desktop de forma sencilla mediante QR. Desde el teléfono, el usuario puede ver los proyectos abiertos en Desktop, consultar sus archivos, abrir un proyecto y acceder a sus terminales reales, incluidos los procesos Codex que estén ejecutándose en ellas. La experiencia debe poder recuperarse cuando Tailscale vuelva a estar disponible, sin exigir escanear otro QR en cada reconexión.

## Requisitos funcionales

- **FR-162 · Proyectos y archivos.** Tras conectar, Android lista los proyectos abiertos en Desktop con identidad estable y estado actual. El usuario puede consultar el árbol y contenido de archivos según el permiso concedido y solicitar abrir un proyecto existente en Desktop. La lista refleja cierres, aperturas y errores; no inventa estados ni expone rutas fuera de los proyectos autorizados.
- **FR-163 · Terminales reales.** Android lista las terminales actuales de cada proyecto autorizado y su estado/salida en vivo, incluida una sesión Codex cuando exista. Cada terminal conserva identidad estable durante la conexión; una terminal cerrada o sustituida se marca como tal y no se presenta como la anterior.
- **FR-164 · Entrada remota.** El usuario puede enviar texto/comandos y teclas especiales desde un mini teclado Android a una terminal elegida. Cada entrada se dirige únicamente a esa terminal mientras el vínculo está conectado; se refleja su resultado real. Cambiar terminal requiere selección explícita. La desconexión invalida la entrada pendiente y Android muestra el estado antes de aceptar nuevos envíos.
- **FR-165 · Emparejamiento persistente y reconexión.** Android inicia el vínculo escaneando un QR presentado por Desktop. La inscripción queda vigente hasta revocación explícita; no vence por tiempo ni por reiniciar una aplicación o reactivar Tailscale. Al volver la conectividad privada, ambos extremos autentican una reconexión firmada y recuperan solo las capacidades aprobadas. Desktop permite inspeccionar y revocar cada dispositivo; Android permite olvidar el vínculo localmente.

## Requisito no funcional

- **NFR-24 · Seguridad, consentimiento y aislamiento.** El emparejamiento exige consentimiento explícito en Desktop y Android y verificación de identidad antes de habilitar capacidades. Los permisos son diferenciados y de mínimo privilegio (lectura de proyectos/archivos, apertura de proyecto y entrada a terminal se autorizan por separado). Tailscale es el transporte privado; no se habilita Funnel ni exposición pública. Las credenciales se protegen en reposo y tránsito; reconexión y cada operación se autentican y firman, con protección contra repetición. Revocar corta acceso activo y persistente. Desktop inicia con acceso remoto desactivado; esta historia no autoriza ni realiza activación real.

## Criterios de aceptación

1. Un flujo de QR permite iniciar una solicitud y comparar identidades; escanearlo por sí solo no concede acceso. Sin aprobación expresa de ambos dispositivos no se muestran proyectos ni se aceptan operaciones.
2. Con permisos aprobados, Android refleja todos los proyectos abiertos y sus terminales reales; puede consultar archivos, pedir abrir un proyecto y seleccionar una terminal para entrada. Las operaciones fallidas muestran errores accionables y no se dirigen a otro proyecto o terminal.
3. El mini teclado envía texto y teclas especiales solo a la terminal seleccionada. Al perder conexión, las entradas nuevas y pendientes quedan bloqueadas o descartadas de forma visible.
4. Tras cerrar y volver a abrir las aplicaciones o reactivar Tailscale, el vínculo inscrito se reconecta con prueba firmada sin nuevo QR y sin ampliar permisos. Un vínculo revocado no se recupera.
5. El usuario puede revocar desde Desktop aun cuando Android no esté conectado; una revocación local desde Android elimina su credencial y requiere nuevo emparejamiento para volver.
6. Las pruebas de Desktop usan clientes/terminales simulados y transporte de laboratorio. No se conecta ni activa el Remote real del usuario.

## Supuestos · S374

- La identidad inscrita es por dispositivo Android y queda válida indefinidamente hasta revocación; las claves no se restauran desde copias inseguras ni se comparten entre dispositivos.
- Desktop es la autoridad para catálogo de proyectos, terminales y permisos. Android presenta y opera las capacidades que Desktop confirma; no guarda en caché estados como si fueran actuales durante desconexión.
- La lectura de archivos se limita a proyectos abiertos y autorizados. La entrada remota equivale a escribir en la PTY seleccionada; no implica interpretar, resumir ni controlar internamente Codex.
- El trabajo de esta historia implementa el lado Desktop y define el contrato requerido. El agente Mobile recibe el encargo de adaptar la APK al contrato; la entrega Android y cualquier activación de acceso real quedan fuera de esta historia.
