# AGCIA · Oportunidades de mejora después de v1.9

**17 de diciembre de 2026 · `master` en `14b9e3d` · Windows 11 y WSL**

## Decisión recomendada

La primera entrega debería proteger el trabajo sin guardar y comprobar a qué terminal llega cada prompt. Son los dos puntos donde una acción cotidiana puede afectar a un archivo o a una conversación distintos de los que el usuario tiene delante.

AGCIA ya cuenta con los componentes necesarios para abordar buena parte de estos problemas. El editor sabe detectar cambios en archivos en segundo plano, existe una función para transferir las vistas entre sesiones y el panel recibe eventos por agente. Conviene reunir esas comprobaciones en todos los caminos de cierre y envío.

| Orden | Cambio | Efecto para quien usa AGCIA | Evidencia | Esfuerzo estimado |
|---|---|---|---|---|
| 1 | Conservar el editor al cerrar la terminal principal | Mantener ediciones, selección y deshacer | Código | Bajo |
| 2 | Revisar todos los archivos al salir o desacoplar | Decidir sobre cada cambio pendiente | Código | Medio |
| 3 | Verificar el destino de prompts y tareas | Evitar envíos a otro agente o programa | Prueba parcial y código | Medio |
| 4 | Hacer recuperable cada envío | Conservar el texto ante interrupciones y colas llenas | Reproducido | Medio |
| 5 | Adaptar la cola a los eventos de cada agente | Evitar turnos bloqueados y sesiones obsoletas | Reproducido con eventos sintéticos | Medio |
| 6 | Distinguir versiones y funciones del helper | Saber cuándo actualizar y qué proveedor está operativo | Reproducido | Bajo |
| 7 | Indexar el historial y corregir la atribución de uso | Encontrar sesiones recientes y asignarlas a su proyecto | Reproducido | Medio |
| 8 | Acotar deshacer y reducir trabajo de pintado | Mantener fluida la edición y la búsqueda en terminal | Pruebas aisladas | Medio |

El orden combina gravedad, frecuencia probable y posibilidad de recuperar el trabajo. El esfuerzo es orientativo. Faltan datos de frecuencia de uso real. Las referencias de código corresponden al commit indicado.

## 1. Proteger el trabajo en curso

[FR-97](../prd.md#L219) exige conservar el estado de cada archivo y pedir confirmación al cerrar con cambios. La [arquitectura del editor](../architecture.md#L675) reúne los archivos de un proyecto en una sola vista. Perder esa vista afecta también a los archivos en segundo plano.

### 1.1 Cerrar una terminal puede reiniciar el editor del proyecto

**Riesgo alto por lectura de código.** Con dos terminales, al cerrar la que da nombre a la pestaña, [`close_pane_at`](../../crates/agm-ui/src/tabs/panes_ops.rs#L574) cambia `Tab.session`. En el [siguiente render](../../crates/agm-ui/src/tabs/render.rs#L72), [`ensure_tree`](../../crates/agm-ui/src/tabs/tree_editor.rs#L137) elimina las vistas cuya clave dejó de existir. [`ensure_viewer`](../../crates/agm-ui/src/tabs/links_palette.rs#L147) puede volver a abrir los archivos desde disco. La [información persistida](../../crates/agm-core/src/openfiles.rs#L17) incluye rutas y posiciones, pero carece del texto pendiente y de la pila de deshacer.

**Cambio mínimo.** Al transferir la sesión principal, usar [`rekey_tab_session`](../../crates/agm-ui/src/tabs/tree_editor.rs#L578) antes del siguiente render, como ya hace [la sustitución de layouts](../../crates/agm-ui/src/tabs/layout_glue.rs#L359). A medio plazo, identificar la pestaña con una clave estable independiente del primer terminal.

**Prueba en Windows.** Con archivos de prueba A y B modificados, dejar B activo, crear una segunda terminal y cerrar la original. Comprobar el texto, los indicadores de cambios, la selección y `Ctrl+Z` en ambos archivos. Repetir cerrando la secundaria como control. El árbol debe conservar la expansión y seguir recibiendo cambios externos.

### 1.2 El cierre de ventana puede saltarse el segundo archivo modificado

**Riesgo alto por lectura de código.** [`guard_window`](../../crates/agm-ui/src/tabs/tree_editor.rs#L470) elige el primer proyecto con cambios. [`CodeView::guard`](../../crates/agm-ui/src/code_view/editing.rs#L293) pregunta por un archivo cada vez. Después de guardar o descartar, [`proceed_editor`](../../crates/agm-ui/src/tabs/tree_editor.rs#L488) vuelve a comprobar al cerrar la pestaña, pero al cerrar la ventana llama a `remove_window()` y al desacoplar llama a `detach_at()` directamente. En GPUI 0.3.12, `remove_window` marca la ventana para retirarla. La [prueba anterior](../qa/136.md#L35) contempló un archivo modificado en segundo plano.

**Cambio propuesto.** Compartir una secuencia de cierre que enumere los archivos pendientes, muestre proyecto y ruta, y compruebe de nuevo al terminar cada guardado. Añadir «Guardar todos», «Revisar» y «Cancelar». Interrumpir el cierre si una escritura falla o se detecta un conflicto. Mantener los editores disponibles si el usuario cancela a mitad del proceso.

**Prueba en Windows.** Modificar A y B en un proyecto y C en otro. Guardar A, cancelar en B y verificar que B y C siguen editables e intactos. Repetir con `Alt+F4`, la cruz de la ventana y `Ctrl+Shift+K` para el proyecto afectado. Al desacoplar, C debe quedar fuera de la operación.

## 2. Hacer fiable el trabajo con varios agentes

[FR-107](../prd.md#L238) exige entregar el prompt a las sesiones elegidas y conservar la cola al reiniciar. Las medidas previstas en [R104 y R105](../architecture.md#L787) dependen de poder identificar el proceso y observar el inicio de cada turno. Los proveedores difieren en las señales que ofrecen.

### 2.1 Un único terminal de agente puede ser el destino equivocado

**Reproducido en la lógica de selección.** Un evento `AfterAgent` de Gemini produjo una sesión `Done` sin PID y elegible para envío. [`pane_matches_agent`](../../crates/agm-ui/src/tabs/queue_glue.rs#L154) aceptó Claude, Codex, OpenCode y Antigravity. Rechazó Bash, que es precisamente donde el [manual](../manual-usuario.md#L92) indica iniciar Gemini. Si queda un único candidato vivo y una sola sesión Gemini, [la ruta sin PID](../../crates/agm-ui/src/tabs/queue_glue.rs#L547) admite ese panel y la [comprobación final](../../crates/agm-ui/src/tabs/queue_glue.rs#L764) repite el mismo criterio. La prueba terminó antes de escribir en una terminal.

**Medida inmediata.** Deshabilitar el envío a Gemini cuando no se pueda verificar su panel. Mostrar el motivo y conservar el prompt. Exigir una coincidencia verificable entre proveedor, conversación y panel tmux antes de enviar. La carpeta sirve para agrupar. Puede haber dos pestañas de la misma carpeta y [el modelo asigna el empate a la primera](../../crates/agm-core/src/panel.rs#L579).

**Aplicar el mismo criterio a otros comandos.** [«Ir al terminal»](../../crates/agm-ui/src/tabs/startup.rs#L377) puede enfocar el primer agente si la identificación falla. [La lista lateral](../../crates/agm-ui/src/term_list.rs#L157) repite el estado más urgente del proyecto en cada fila de agente. [Las tareas](../../crates/agm-ui/src/tabs/tasks_glue.rs#L779) ofrecen todos los paneles y [al reutilizar uno](../../crates/agm-ui/src/tabs/tasks_glue.rs#L861) comprueban si está vivo. Una tarea debería ir a un shell disponible en la carpeta esperada. Si hay otro programa en primer plano, ofrecer un shell nuevo.

**Criterio de aceptación.** Probar dos proveedores, dos sesiones del mismo proveedor, un agente abierto desde Bash, dos pestañas de la misma ruta y un proceso que termina durante la confirmación. Ante ambigüedad, cero bytes enviados y texto recuperable. Al navegar, señalar qué panel se identificó o permitir elegirlo.

### 2.2 La cola puede perder una petición antes de entregarla

| Prueba con el núcleo real | Resultado |
|---|---|
| Encolar «uno» y «dos», recibir `Done` y serializar antes de resolver el terminal | Solo «dos» quedó en el JSON. Una interrupción en ese intervalo deja «uno» sin recuperar. |
| Despachar desde una cola de 20, añadir otro elemento e intentar devolver el primero tras un fallo | `abort_dispatch` devolvió `false`. La interfaz descarta ese resultado. |
| Encolar 20 textos válidos de 8 KiB en cada una de 51 sesiones y reabrir el JSON | El archivo alcanzó 8.423.764 bytes. Al superar los 8.388.608 admitidos, el lector abrió cero elementos y conservó una copia `.bad`. Es un caso límite recuperable. |

El núcleo [extrae el primer elemento](../../crates/agm-core/src/promptq.rs#L748) y [programa el guardado](../../crates/agm-core/src/promptq.rs#L1082) antes de resolver el destino. [`send_prompt_bytes`](../../crates/agm-ui/src/term_view/paste.rs#L82) devuelve éxito al solicitar la escritura. La [ruta de envío](../../crates/agm-ui/src/tabs/queue_glue.rs#L784) ya lo registra como entregado. La PTY aún puede cerrarse y [vaciar lo pendiente](../../crates/agm-core/src/ptywriter.rs#L137).

**Cambio propuesto.** Reservar el elemento en su cola hasta conocer el resultado. Distinguir «Pendiente», «Enviando» y «Sin confirmar». Tras una interrupción, mostrar el texto y pedir revisión antes de reintentar para evitar duplicados. Mantener la pausa al reiniciar. Aplicar el límite del JSON serializado antes de aceptar una edición o alta y [propagar los fallos de escritura](../../crates/agm-core/src/promptq.rs#L953). Probar interrupciones antes y después de escribir, cola llena, disco sin espacio y reapertura.

### 2.3 Codex puede quedar indefinidamente en «envío»

**Condición reproducida.** Con dos prompts y tres eventos sucesivos `agent-turn-complete` para la misma sesión, el modelo generó **1, 0 y 0** despachos. Quedó un prompt pendiente con `in_flight = true`. [El adaptador](../../crates/agm-core/src/codex.rs#L126) convierte ese evento en `Stop` y [la cola](../../crates/agm-core/src/promptq.rs#L743) espera `Working` para liberar el envío. Un flujo que solo anuncia finales de turno no proporciona esa transición. En otra comprobación, después de 50 minutos simulados y listados vacíos, las sesiones Codex y Gemini creadas por eventos seguían vivas. [El cierre por ausencia](../../crates/agm-core/src/panel.rs#L1196) solo cubre Claude y Antigravity.

**Cambio propuesto.** Declarar por proveedor qué señales permiten confirmar un turno nuevo. Usar el identificador de turno cuando exista, ignorar eventos duplicados y ofrecer avance manual si la evidencia es insuficiente. Al perder la asociación con el proceso, marcar «Sin confirmar» y pausar. Una lista que solo cubre otros proveedores tampoco demuestra el cierre.

### 2.4 Restaurar cada conversación después de perder tmux

La restauración con tmux vivo conserva el proceso. Si tmux murió, [`launch_line`](../../crates/agm-core/src/recover.rs#L56) usa la conversación más reciente. Con dos identificadores distintos obtuve la misma orden de recuperación para cada proveedor compatible. Es el comportamiento [documentado](../manual-usuario.md#L322), con una limitación práctica cuando hay dos conversaciones del mismo agente en una carpeta.

**Oportunidad.** Guardar en [`PaneState`](../../crates/agm-core/src/state.rs#L15) el proveedor y el identificador de conversación verificado. Reanudar por ID cuando corresponda. Si falta o ya no existe, ofrecer el historial del proyecto y mantener sus colas pausadas. Probar dos conversaciones diferentes y la pérdida de un servidor tmux de prueba.

## 3. Historial, métricas y actualizaciones

### 3.1 El historial puede quedar vacío sin avisar

Con el helper real y 2.001 archivos sintéticos de Codex, coloqué la única sesión del proyecto en la última entrada del recorrido. El historial devolvió cero sesiones y `truncated=false`. El contexto por ID quedó vacío, aunque por ruta devolvió 12.345 tokens. Al retirar un archivo de otro proyecto reaparecieron la sesión y su contexto.

El [recorrido](../../crates/agm-helper/src/transcripts.rs#L770) corta antes de ordenar y [filtrar por proyecto](../../crates/agm-helper/src/transcripts.rs#L1009). Además, [la resolución por ID](../../crates/agm-helper/src/transcripts.rs#L984) repite el recorrido por cada sesión. Con 2.000 archivos, la mediana de tres consultas de contexto fue 14,3 ms para un ID y 138 ms para diez en un lote, en WSL y compilación de desarrollo.

**Cambio propuesto.** Resolver todo el lote con un recorrido, reutilizar un índice de ID, ruta, proyecto y fecha, e indicar explícitamente cualquier recorte de origen. No guardar texto de conversaciones en el índice. Validar que la sesión más reciente aparece aunque el orden del directorio sea desfavorable. Medir por separado el objetivo de [200 sesiones en menos de 500 ms](../prd.md#L236) definido para Claude y usarlo como referencia para Codex.

### 3.2 La caché puede atribuir actividad de Codex al proyecto incorrecto

Indizar un registro sin carpeta, completarlo con `/work/proyecto` y consultar de nuevo conservó `project=codex`, incluso tras releer el archivo. Una caché nueva sobre el mismo registro produjo `-work-proyecto`. El [lector actual](../../crates/agm-helper/src/usage.rs#L352) calcula la carpeta, pero [el refresco](../../crates/agm-helper/src/usage.rs#L955) solo la asigna al crear la entrada. La versión anterior guardaba el valor genérico.

Actualizar los metadatos de las entradas existentes cuando haya una carpeta fiable. Conservar los acumulados y el historial de archivos desaparecidos. Comparar una actualización desde v1.9 con una instalación limpia y verificar igualdad por proyecto y de totales.

### 3.3 Un helper antiguo puede aparecer al día

El cierre v1.9 y el código actual anuncian `0.1.0`, protocolo 1 y las mismas capacidades estáticas. [`assess`](../../crates/agm-core/src/helper_install.rs#L104) devolvió `Ok` con las capacidades requeridas presentes en v1.9, aunque el soporte posterior de OpenCode y del historial Codex aún faltaba allí. Además, [la detección de hooks](../../crates/agm-core/src/panel_driver.rs#L193) considera instalado el conjunto cuando encuentra una marca de cualquier proveedor.

Añadir capacidades explícitas para el historial y los eventos de cada proveedor en [`HelloOk`](../../crates/agm-helper/src/main.rs#L513). Mostrar en Diagnóstico la compilación de la aplicación, el helper conectado y, por agente, la configuración detectada, el último evento y las funciones disponibles. Ofrecer «Actualizar» o «Comprobar» donde corresponda. Probar con un helper de v1.9 y con un solo proveedor configurado.

## 4. Rendimiento que merece atención

El [cierre de v1.9](../v1-9-resultados.md#L18) registró buen arranque templado (171,0–172,6 ms), latencia interna de tecla (0,97–1,24 ms) y restauración de diez paneles (1,31–1,35 s). Son mediciones anteriores a los últimos cambios. Hay dos diferencias entre la comparación con v1.7 y los [objetivos absolutos](../prd.md#L262).

| Métrica | Cierre de v1.9 | Lectura y siguiente medición |
|---|---|---|
| RAM de diez paneles | 194,7–195,1 MB de memoria privada, estable frente a v1.7 | Supera el objetivo de 150 MB y queda dentro del límite marginal de 250 MB. Verificar el total del árbol de procesos según NFR-4 y separar aplicación, ConPTY y procesos auxiliares. |
| Salida masiva | 30,2–30,3 fps, p99 de 37,71–38,11 ms | La tasa queda por debajo de los 60 fps y el p99 supera los 16,7 ms. Repetir registrando foco, frecuencia del monitor y tema. [GPUI limita ventanas inactivas a 30 fps](../../bench/README.md#L35). Falta comprobar si ese límite influyó en la medición. |

**Deshacer tras recargas.** En un documento ASCII de 1 MiB, alterné dos versiones veinte veces con `Document::adopt_reload`. Cambiar solo el primer carácter retuvo 3.488 bytes adicionales. Cambiar el primero y el penúltimo retuvo **41.946.168 bytes, unos 40 MiB**. Las veinte operaciones se pudieron deshacer. [El algoritmo](../../crates/agm-core/src/editor.rs#L615) guarda el bloque entre el prefijo y el sufijo comunes, con un máximo de [5.000 pasos](../../crates/agm-core/src/editor.rs#L214). Se midieron bytes vivos del asignador de Rust en el núcleo, sin la interfaz.

Probar diferencias por bloques para cambios alejados, mantener un solo paso por recarga y limitar también los bytes de historial. Medir veinte archivos abiertos y recargas sucesivas por separado. Conservar el último cambio deshacible y la detección de conflictos al guardar.

**Búsqueda en terminal.** [Cada celda de una fila reconstruida](../../crates/agm-ui/src/term_view/rows.rs#L164) examina todos los resaltados visibles que le entrega [el pintado](../../crates/agm-ui/src/term_view/paint.rs#L659). Aislé ese bucle en Rust optimizado con 120 × 40 celdas y 21 repeticiones. Para 2.400 coincidencias visibles, la mediana bajó de **3,97 a 0,19 ms** al limitar la búsqueda a los intervalos de cada fila. Con 400 pasó de 0,69 a 0,03 ms. Son tiempos del cálculo aislado. Falta medir el fotograma completo en Windows.

También conviene reutilizar el resultado de [ajustar el contraste](../../crates/agm-ui/src/term_view/rows.rs#L361) en tramos del mismo color. Para 4.800 celdas con gris claro sobre fondo claro, la función aislada costó 6,24 ms frente a 1,01 ms con texto oscuro sobre el mismo fondo. Validar selección, caracteres anchos, colores ANSI y cambio en caliente en los cuatro temas.

## 5. Mejoras visibles para el uso diario

| Función propuesta | Punto de partida | Cómo comprobar su utilidad |
|---|---|---|
| **Siguiente sesión que requiere atención** | El [panel ya ordena por urgencia](../../crates/agm-ui/src/panel_view.rs#L152). Convertir los recuentos en filtros y ofrecer un comando para saltar al siguiente permiso, error o pregunta. | Con diez proyectos, llegar a la siguiente sesión identificada con una acción y sin sondeo adicional. |
| **Comparar antes de resolver un conflicto** | El [editor detecta cambios externos](../../crates/agm-ui/src/code_view/extwatch.rs#L224) y existe un [motor de diferencias](../../crates/agm-core/src/linediff.rs#L40). Mostrar el búfer frente al disco junto a «Recargar» y «Mantener los míos». | Si el usuario y un agente modifican líneas distintas, poder revisar y conservar ambas sin salir de AGCIA. |
| **Revisar cambios por proyecto** | Reunir las marcas Git del árbol y el diff por archivo en una lista navegable desde el Panel. | Abrir el primer cambio y avanzar al siguiente sin recorrer carpetas. No atribuir cambios a un agente sin evidencia. |
| **Colas pendientes al volver** | Las colas ya arrancan en pausa. Dar acceso también a las que perdieron su sesión, con opciones de copiar, reasignar con confirmación o descartar. | Recuperar el texto de una sesión cerrada sin editar `queues.json` ni provocar un envío automático. |

## 6. Verificación y límites

- Analicé el código local, el PRD, el documento de arquitectura, el manual y los informes de pruebas. Entre el cierre `ba72133` y `14b9e3d` cambiaron 61 archivos. El informe evalúa el repositorio y no identifica qué ejecutable está instalado.
- En WSL, `cargo fmt --all --check` y la compilación de `agm-core`, `agm-proto` y `agm-helper` pasaron. En la selección ejecutada pasaron **1.229 pruebas distintas** y quedaron **11 ignoradas**. Las 17 inicialmente bloqueadas por los permisos del entorno pasaron en una segunda ejecución. Se usaron datos temporales para los experimentos, sin enviar prompts a agentes reales.
- La selección cubrió las bibliotecas de núcleo, protocolo, archivos, Git, Markdown, árbol y tema, el binario del helper y pruebas de integración de historial, uso, editor, vigilancia de archivos, temas y orden del árbol. No se ejecutaron la interfaz de Windows ni la verificación completa de distribución. Los riesgos de cierre requieren una prueba de extremo a extremo con documentos desechables.
- [`check.sh`](../../scripts/check.sh#L46) deja fuera las suites propias de `agm-md`, `agm-git` y `agm-fsops` y varias integraciones de `agm-core`. El [cierre anterior](../qa/170.md#L9) registró pruebas adicionales. Incorporar esas suites al script y añadir pruebas específicas de cierres y envíos con varios agentes. Publicar por separado los resultados de los [criterios diferidos de editor e historial](../stories/170-cierre-v1-9-nfr.md#L11) que no figuran en el resumen de v1.9.
- Corregir la contradicción del manual sobre `Ctrl+Z`. La [sección de recarga](../manual-usuario.md#L265) y [la prueba de la función](../qa/145.md) confirman que una recarga silenciosa se puede deshacer. La [tabla de atajos](../manual-usuario.md#L663) aún indica lo contrario.

**Orden de entrega sugerido.** Resolver primero los puntos 1 a 3 de la tabla inicial con pruebas de cierre y destino. Después asegurar la recuperación de colas y sesiones, distinguir capacidades del helper y corregir el historial. Medir el rendimiento en Windows antes de adoptar las optimizaciones de pintado. Como primera ampliación de producto elegiría «Siguiente sesión que requiere atención» una vez que el destino de cada sesión sea fiable.
