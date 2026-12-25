# Manual de usuario de AGCIA

Este manual describe la versión 1.7 de AGCIA (los enlaces de ruta de la terminal son de la versión 1.5), ampliado con las funciones de edición de la v1.8 y las de sesiones y terminal de la v1.9. Está dentro de la propia aplicación: no necesita red ni archivos externos. Para abrirlo, elige **Ayuda → Manual de usuario** en la barra de título, o pulsa `F1` o `Alt+H` (ambas solo cuando el foco no está en un terminal; desde una terminal usa el menú con el ratón o la paleta) y luego `Enter`. Se lee como cualquier texto: desplázate con la rueda o con las flechas, `RePág` y `AvPág`; `Alt+Shift+Z` activa o desactiva el ajuste de línea. Con `Esc` (o con la «×» de su pestaña) vuelves a lo que estabas haciendo. El manual es de solo lectura: no se puede editar. Para cambiar el tema, los atajos, el zoom y demás, ve a [Configuración](#configuración).

## Qué es AGCIA

AGCIA es un gestor de proyectos para trabajar con agentes de programación en terminal (Claude Code, Antigravity, Codex CLI, OpenCode y Gemini CLI). En una sola ventana reúne, por cada carpeta de proyecto, tres cosas: un **árbol de archivos**, un **visor/editor de código** y una o varias **terminales** donde corre el shell o el agente. Además tiene un **Panel** que muestra de un vistazo qué sesiones están trabajando, esperando un permiso, esperando entrada o terminadas (con su proveedor, uso de contexto, historial reanudable, envío múltiple y cola de prompts), y una vista de **Uso de IA y trabajo** con tus cifras de consumo.

Las terminales viven dentro de tmux en WSL (Linux en Windows). Eso significa que **cerrar la ventana no mata lo que estaba corriendo**: al volver a abrir AGCIA se reconectan a sus sesiones. Los proyectos pueden estar en una carpeta de Windows (`C:\...`) o de WSL (`/home/...`).

Partes de la ventana, de arriba abajo:

- **Barra de título**: la marca `<A>`, los menús **Archivo** y **Ayuda**, el nombre del proyecto activo (zona para arrastrar la ventana) y los botones de minimizar, maximizar y cerrar.
- **Barra de pestañas**: «Panel», una pestaña por proyecto y el botón «+» para abrir otra carpeta.
- **Área de trabajo** del proyecto activo: árbol a la izquierda, visor/editor en el centro (cuando hay un archivo abierto) y terminales a la derecha.
- **Barra de estado**: ruta del proyecto, rama de git y recuentos, fase/feature del framework `agf` si existe, y el número de sesiones.

## Proyectos y pestañas

Cada proyecto es una carpeta y ocupa una pestaña. Para abrir uno: menú **Archivo → Abrir carpeta…** (o `Ctrl+Shift+T`, o el botón «+»). Se abre el selector de carpetas de Windows; sirve una carpeta de Windows o una ruta de WSL (`\\wsl$\...`). Si la carpeta ya está abierta, AGCIA te lleva a su pestaña en lugar de duplicarla. Si cancelas el selector no pasa nada.

### Abrir desde la terminal

```text
agcia .
agcia "src/archivo con espacios.rs"
```

En PowerShell, CMD o WSL, `agcia .` abre la carpeta actual como proyecto o enfoca su pestaña si ya estaba abierta. Una ruta de archivo abre el editor en el proyecto abierto más cercano que contiene el archivo. Si aún no hay un proyecto para él, AGCIA abre su carpeta padre. Las rutas relativas se resuelven desde la terminal donde escribiste el comando. Pon entre comillas las rutas con espacios y usa `--` antes de un nombre que empiece por guion.

Si AGCIA ya está abierto, la solicitud llega a su ventana. Una ruta inexistente produce un error en la terminal sin crear una pestaña.

### El menú Archivo

Se abre con un clic en «Archivo», con `Ctrl+Shift+O` (desde cualquier foco) o con `Alt+F` (solo cuando el foco no está en un terminal; en el terminal `Alt+F` sigue siendo «avanzar una palabra» de readline). Contiene:

- **Abrir carpeta…**: el selector de carpetas.
- **Abrir Claude aquí**, **Abrir Antigravity aquí**, **Abrir Codex aquí**, **Abrir OpenCode aquí** y **Recuperar terminal**: acciones del proyecto activo (ver más abajo).
- **Uso de IA y trabajo**: abre la vista de uso (`Ctrl+Shift+U`).
- **Favoritas**: carpetas que fijaste. Un clic abre (o enfoca) su pestaña.
- **Recientes**: las últimas carpetas abiertas, la más reciente primero (hasta 10, sin repetir). **Borrar recientes** vacía la lista.

Dentro del menú puedes moverte con `↑` y `↓`, activar con `Enter`, cerrar con `Esc` o con un clic fuera. Con `Espacio` sobre una carpeta la fijas o la quitas de favoritas (la estrella ★); con `Supr` la quitas de la lista. Una carpeta que ya no existe aparece atenuada con el aviso «no existe» y puedes quitarla. Las listas se guardan entre sesiones. También puedes fijar o quitar la carpeta activa desde la paleta (`Ctrl+Shift+P`).

### Pestañas

- Clic en una pestaña para activarla; **×** (o `Ctrl+Shift+W`) la cierra. Cerrar una pestaña **termina las terminales de ese proyecto**. Si hay un programa corriendo en alguna de ellas, AGCIA pide confirmación.
- `Ctrl+Shift+K` cierra la pestaña **sin terminar sus terminales**: siguen vivas en tmux y, al volver a abrir esa carpeta, se reenganchan con sus divisiones.
- Arrastra una pestaña, o usa `Ctrl+Shift+←` y `Ctrl+Shift+→`, para reordenarla.
- `Ctrl+Tab` / `Ctrl+AvPág` pasan a la pestaña siguiente y `Ctrl+Shift+Tab` / `Ctrl+RePág` a la anterior. La rueda empieza en «Panel».
- La ventana no se puede hacer más pequeña que 640×400 píxeles.
- **Abrir una carpeta no bloquea AGCIA**: la pestaña aparece al instante con el estado «abriendo…» mientras se comprueba la carpeta y las sesiones de tmux en segundo plano (varias carpetas con `--open` muestran antes la ventana que cualquier comprobación). Si WSL no responde en 10 s o la ruta no existe, la pestaña muestra el motivo con **Reintentar** y **Cerrar**; una apertura fallida no se guarda ni entra en Recientes. Mientras una pestaña está «abriendo…», los atajos de proyecto (dividir, cerrar panel, `Ctrl+Shift+K`…) no actúan sobre la pestaña anterior que no ves.

### Barra de título

La barra se comporta como la de Windows 11: arrastra para mover la ventana, doble clic para maximizar o restaurar, y Aero Snap y Snap Layouts funcionan. Un clic en la marca `<A>` (o `Alt+Espacio`) abre el menú del sistema de la ventana.

## Terminales y paneles

Cada proyecto tiene una o varias terminales. Cada una es un panel con su propia sesión de tmux (`<proyecto>-<n>`) abierta en la carpeta del proyecto.

- **Abrir un agente**. Junto a **+** están los iconos de Claude, Antigravity, Codex y OpenCode, en ese orden. Pasa el puntero sobre cada uno para ver su nombre. También puedes buscar al agente en la paleta con `Ctrl+Shift+P`.
- **Nueva terminal**: el botón «+» de la lista de terminales (o «Nuevo terminal» en la paleta, `Ctrl+Shift+P`). Siempre es un shell; para `claude` usa «Abrir Claude aquí».
- **Lista de terminales**: muestra cada terminal con su nombre (por ejemplo «bash 1» o «claude 2»); la activa aparece resaltada y un clic enfoca esa terminal. La «×» de cada una la cierra (con confirmación si hay un programa corriendo).
- **Dividir**: `Ctrl+Shift+D` o `Ctrl+Shift+H` dividen en **columnas** (la nueva a un lado); `Ctrl+Shift+E` o `Ctrl+Shift+J` dividen en **filas** (la nueva debajo). La nueva terminal es un shell.
- **Mover el foco** entre terminales vecinas: `Alt+Shift` más una flecha. Con una sola terminal estas teclas siguen yendo a ella.
- **Cerrar la terminal enfocada**: `Ctrl+Shift+X`. Si es la única, el aviso te recuerda que `Ctrl+Shift+W` cierra la pestaña.
- **Redimensionar**: arrastra el separador entre dos terminales.
- **Maximizar**: con dos o más terminales, `Ctrl+Shift+M` (o el icono de las cuatro esquinas de la cabecera) hace que la activa ocupe todo el área; la cabecera muestra «n / m» con las flechas ‹ › para ir a la anterior o siguiente y el icono de restaurar. No se pierde nada: las demás terminales siguen vivas y la división vuelve exactamente como estaba. `Ctrl+Shift+AvPág` y `Ctrl+Shift+RePág` pasan a la terminal siguiente o anterior (con vuelta); si había una maximizada, la nueva pasa a ocupar la pantalla.
- **Seleccionar y copiar**: arrastrar con el botón izquierdo selecciona localmente el texto de la terminal, lo copia al portapapeles al soltar y **mantiene la selección resaltada** (un clic simple o teclear la limpia). Con texto seleccionado, **`Ctrl+C` copia la selección** sin enviar `^C` ni interrumpir el programa; sin selección, `Ctrl+C` envía el `^C` normal al programa. `Ctrl+Shift+C` y `Ctrl+Insert` copian siempre. El clic derecho abre un menú con «Copiar» y «Pegar»; con `Mayús` pulsada el clic derecho se envía al programa de la terminal (por ejemplo, un TUI con ratón).
- **Historial**: `Shift+RePág` / `Shift+AvPág` recorren lo que ya salió de pantalla; `Shift+Inicio` / `Shift+Fin` van al principio o al final. En programas de pantalla completa (vim, el TUI de claude) estas teclas van al programa. Cuando hay historial, la terminal muestra además una **barra de desplazamiento** a la derecha (ver «Barras de desplazamiento»). Para buscar texto en el historial, pulsa `Ctrl+Shift+F` (ver más abajo).
- **Salto de línea sin enviar**: `Shift+Enter` (o `Alt+Enter`) escribe un salto de línea en el prompt de `claude` sin enviar el mensaje.

### Buscar en el historial de la terminal (`Ctrl+Shift+F`)

Con el foco en una terminal, **`Ctrl+Shift+F`** abre en la esquina superior derecha la **banda de búsqueda en el scrollback** (sin cambiar el tamaño de la terminal ni provocar reflow en tmux). Busca de forma literal en el historial de esa sesión de tmux hasta las últimas **50 000 líneas** (tope 5 000 coincidencias) sin bloquear la ventana. Fuera del terminal, `Ctrl+Shift+F` sigue abriendo la búsqueda en todo el proyecto.

- **Texto inicial**: si tenías seleccionada una línea antes de abrirla, se rellena sola en el campo de búsqueda.
- **Opciones y navegación**: `Enter` o `↓` saltan a la coincidencia siguiente; `Mayús+Enter` o `↑`, a la anterior (al llegar al extremo da la vuelta). `Alt+C` o el botón **Aa** alternan si distingue mayúsculas y minúsculas. Si no hay coincidencias o falta sesión de tmux (o el ayudante necesita actualizarse), la banda lo indica.
- **Cerrar y volver a escribir**: `Esc` (o la «×» de la banda) cierra la búsqueda, limpia los resaltados, sale del modo copia de tmux y te devuelve al fondo para que puedas seguir escribiendo al instante.

### Enlaces de ruta en la terminal (`Ctrl+clic`)

Como en VS Code, las rutas que aparecen en la terminal (por ejemplo las que escribe Claude Code en `Read(src/a.rs)`, `Update(a.rs)` o `⎿ src/a.rs:12`, o las de un compilador) se abren con **`Ctrl+clic`**. Mantén `Ctrl` pulsado: el tramo bajo el puntero se subraya (con el color de acento) y el cursor pasa a mano; el clic izquierdo lo abre. Al soltar `Ctrl` el subrayado desaparece al instante.

- **Qué rutas se reconocen**: absolutas de Linux (`/home/yo/a.rs`), con `~/`, relativas (`src/a.rs`, `./a`, `../a`), de Windows (`C:\Users\yo\a.rs`, `C:/Users/yo/a.rs`) y de red de WSL (`\\wsl.localhost\Ubuntu\home\yo\a.rs`). Pueden llevar la posición: `a.rs:12`, `a.rs:12:5`, `a.rs:12-20`, `a.rs (línea 12)`, `a.rs (línea 12, col 3)` o `a.rs, line 12`. Funcionan dentro de comillas, comillas invertidas, paréntesis, corchetes o «», sin incluir el delimitador, y sin la puntuación final (`src/a.rs:12:5.` abre `src/a.rs` en la línea 12, columna 5).
- **Solo se enlaza lo que existe**: una ruta que no existe, o que es solo texto como `1.5`, `v2.0`, `and/or` o `example.com`, no se subraya ni hace nada. La existencia se comprueba en segundo plano (nunca se espera al pintar) y se recuerda unos segundos; la primera vez que pasas sobre una ruta puede tardar un instante en subrayarse. Las rutas relativas se buscan primero en la **carpeta actual de esa terminal** (la que muestra tmux, así que un `cd` se tiene en cuenta al pulsar `Intro`) y después en la carpeta del proyecto; gana la primera que exista.
- **Qué abre**: un archivo de texto, en el visor/editor del proyecto con el cursor en `línea:columna` (si el archivo ya estaba abierto solo mueve el cursor y conserva lo que tengas sin guardar); una imagen, en el visor de imágenes; una carpeta, **la revela en el árbol** (despliega y selecciona, sin cambiar el visor); un binario, el mismo aviso que al abrirlo desde el árbol. Una ruta **fuera del proyecto** se abre en el visor con su nombre completo si existe y se puede leer (WSL de la misma distro o Windows), sin tocar el árbol; si no, aparece el aviso «No se puede abrir …». Una ruta de Windows en una terminal de WSL abre el mismo archivo que su equivalente `/mnt/c/...`.
- **URLs y OSC 8**: las direcciones web visibles que empiezan por `http` o `https` se abren en el navegador predeterminado de Windows (sin el paréntesis o la puntuación final). Nunca se abre otro esquema (`file:`, `javascript:`, etc.) ni se ejecuta nada. Si el programa emite hipervínculos OSC 8 y tmux los pasa, se usa su destino en lugar del texto visible. AGCIA pide a tmux ≥ 3.4 que los pase solo en **servidores tmux nuevos** (su propia configuración; no toca tu `~/.tmux.conf` ni reinicia ningún servidor): las sesiones ya abiertas no los pasan hasta que su servidor se reinicie, y con tmux anterior a 3.4 no hay OSC 8; el resto del gesto funciona igual.
- **Rutas partidas**: si el ajuste de línea parte una ruta o URL entre filas contiguas (hasta 4), se reconoce como un solo enlace y se subrayan ambos tramos. Si el programa corta por su cuenta con saltos de línea duros (a veces Claude Code), solo se enlaza lo que cabe entero en una fila; dos rutas en filas contiguas nunca se fusionan.
- **Historial y modo copia**: funciona sobre lo que ves, también con la terminal desplazada por el historial o en modo copia de tmux; allí `Ctrl+clic` abre el archivo sin salir del modo copia ni cambiar la selección.
- **El clic no llega al programa**: `Ctrl+clic` (y el movimiento con `Ctrl` pulsado) no se envía a tmux, a Claude Code ni a vim aunque pidan ratón. Sobre texto que no es un enlace no hace nada. Clic simple, arrastre, doble o triple clic, rueda, `Mayús+clic` (selección local), clic derecho y modo copia se comportan como siempre; `Ctrl+Mayús+clic` no es este gesto y no hay menú «Abrir enlace».

Límites y avisos:

- Los nombres con **espacios** solo se reconocen entre comillas, comillas invertidas o «»; sin ellas, la ruta termina en el primer espacio.
- Tras **soltar `Ctrl` sin mover el ratón** el subrayado se quita enseguida, pero el cursor sigue siendo la mano hasta el siguiente movimiento (límite de Windows). Si la ventana no tiene el foco, el subrayado aparece al primer movimiento del ratón con `Ctrl` pulsado.
- Con un **ayudante de WSL anterior a la versión 1.5** (el que se instaló con una versión antigua) la comprobación de existencia es más lenta, con como máximo 4 candidatos por pasada, y la carpeta actual de la terminal y el `~` no se resuelven: solo se prueba la carpeta del proyecto. Reinstálalo con `bash scripts/install-helper.sh` y reinicia AGCIA. En ese modo degradado (consultas por `wsl.exe` en vez del ayudante) `~/...` tampoco se expande.
- En terminales sin tmux solo se prueba la carpeta del proyecto, no la carpeta actual del programa.
- Las rutas de otra distribución de WSL o de un recurso de red no se abren.

## Shell o Claude

Abrir una carpeta crea una terminal con el **shell** en esa carpeta: AGCIA no ejecuta ningún agente por su cuenta. Para lanzar un agente en un panel nuevo de la carpeta del proyecto usa **Abrir Claude aquí** (`Ctrl+Shift+L`, menú Archivo, paleta o barra de cabecera), **Abrir Antigravity aquí** (`agy`), **Abrir Codex aquí** (`codex`) o **Abrir OpenCode aquí** (`opencode`). Nunca escriben el comando dentro de un shell que estés usando. También puedes lanzar `gemini` a mano en cualquier shell.

Si tmux se pierde, AGCIA intenta recuperar cada conversación por el identificador guardado en su panel. Dos terminales de agente que comparten carpeta pueden retomar conversaciones diferentes. Una terminal de shell vuelve a abrirse en la carpeta del proyecto. Para elegir una conversación, abre el [historial de sesiones](#historial-de-sesiones-y-reanudar-ctrlshifta) con `Ctrl+Shift+A`.

## Recuperar un terminal

A veces no se puede escribir en una terminal: tmux se quedó en **modo copia** (por ejemplo, tras girar la rueda o seleccionar arrastrando), quedó un diálogo oculto reteniendo el teclado, o el cliente de tmux se desconectó. No hace falta reiniciar AGCIA:

- Pulsa `Ctrl+Shift+R` desde cualquier sitio, o elige **Recuperar terminal** (menú Archivo, paleta con `>`, o el botón «Recuperar» de la banda).
- Cuando tmux está en modo copia, el panel muestra una banda «Modo copia · Esc para salir · Ctrl+Shift+R». `Esc` sale del modo copia.
- **Teclear en modo copia sale del modo**: una tecla imprimible o `Enter` con el panel en modo copia (por ejemplo, tras girar la rueda) lo cierra y entrega esa tecla al terminal, de modo que «ls» + `Enter` ejecuta `ls` sin pulsar `Esc` antes. El modo copia solo se inicia desde AGCIA (rueda, barra, arrastre); no hay búsqueda ni selección de tmux con el teclado.
- «Recuperar» sale del modo copia, libera cualquier bloqueo de teclado obsoleto, devuelve el foco al terminal y, si el cliente de tmux murió, se reengancha a la **misma sesión**. No mata la sesión, no pierde el historial ni el programa que estaba corriendo.

## Barras de desplazamiento

El árbol de archivos, el visor/editor (también este manual), las terminales, la vista «Uso de IA y trabajo» y el Panel muestran una **barra vertical** en su borde derecho, como en VS Code. Solo aparece cuando el contenido no cabe; si cabe, no hay barra ni se reserva hueco. Al expandir carpetas, abrir un archivo largo, activar el ajuste de línea o cambiar el tamaño de la ventana, la barra aparece, desaparece o se recalcula sola.

- **Aspecto**: en reposo es fina y tenue. Se ve entera al pasar el ratón por la zona o al desplazarte, y se vuelve a atenuar al cabo de un segundo. Con el ratón encima de la barra se ensancha para agarrarla mejor. El tamaño del pulgar es proporcional a la parte visible y su posición es la del contenido que ves.
- **Arrastrar el pulgar** desplaza el contenido. El arrastre sigue aunque el ratón salga de la vista o de la ventana, hasta que sueltas el botón.
- **Clic en el canal** (la zona de la barra fuera del pulgar): avanza una página hacia el punto pulsado. Con `Shift` pulsado, salta directamente a ese punto.
- **La rueda** del ratón funciona igual que siempre, con o sin barra.
- **No molesta**: usar la barra no cambia el foco ni el teclado, no mueve el cursor ni la selección del editor y no interfiere con seleccionar texto, arrastrar archivos ni con los divisores (en el borde entre dos zonas manda el divisor). El clic derecho sobre la propia barra no abre menús: hazlo sobre las filas o el texto.
- **Imágenes**: en el visor de imágenes hay barra vertical y horizontal cuando la imagen no cabe (ver «Imágenes»). En el editor no hay barra horizontal.

### Barra en las terminales

La barra de una terminal refleja el **historial de tmux** de esa sesión (lo que ya salió de la pantalla), no solo lo que se ve. Cada terminal tiene la suya, también con varias divididas o con una maximizada.

- **Al fondo**: con la vista viva (lo último que salió) el pulgar está abajo del todo.
- **Subir** con la rueda, arrastrando el pulgar o con un clic en el canal pone tmux en **modo copia** (aparece la banda «Modo copia · Esc para salir · Ctrl+Shift+R») y el pulgar sube a la posición del historial que estás viendo.
- **Volver a la vista viva**: arrastra el pulgar hasta abajo del todo y suelta, o pulsa `Esc` (o `Ctrl+Shift+R`, «Recuperar terminal»). Al volver, el pulgar baja al fondo y puedes escribir como siempre; lo que teclees mientras tanto no se pierde.
- **Sin barra**: en programas de pantalla completa (vim, less, htop…) o cuando la terminal aún no tiene historial.
- **Modo lento**: la barra de la terminal habla con tmux a través del ayudante de WSL. Si el ayudante instalado es antiguo, aparece una sola vez el aviso «Barra de la terminal en modo lento: reinstala el helper para una barra fluida». La barra sigue funcionando, pero no se actualiza sola mientras sale texto (lo hace al pasar el ratón por la terminal o al usar la rueda o la barra) y al arrastrar el pulgar el historial se coloca **al soltar** (no mientras arrastras). Para la barra fluida, reinstala el ayudante (ver «Solución de problemas»).
- **Coste**: AGCIA no pregunta nada a tmux mientras la terminal está en reposo. Con salida continua (por ejemplo, `claude` trabajando) actualiza la barra como mucho una vez cada dos segundos y solo en las terminales visibles.

## Árbol de archivos

El árbol de la izquierda muestra la carpeta del proyecto, con las carpetas primero y luego los archivos, ordenados sin distinguir mayúsculas y con **orden natural** de números (`9-a` antes que `10-a` y que `100-a`). Un **clic izquierdo en el espacio vacío** bajo las filas deselecciona todo: `Ctrl+V` y «nuevo» actúan entonces en la raíz del proyecto. Muestra también los archivos y carpetas que Git ignora y se actualiza al cambiar el contenido de las carpetas. El directorio interno `.git` queda fuera del árbol. Cada tipo de archivo tiene su icono con color propio (Rust, Python, JavaScript, HTML, JSON, Markdown, imágenes, etc.; las carpetas especiales como `node_modules` también). `Ctrl+Shift+B` (desde cualquier foco) o `Ctrl+B` (solo fuera del terminal) muestra u oculta el árbol.

- **Abrir un archivo**: un **clic** lo abre como vista previa, y el foco se queda en el árbol (así puedes seguir con `↑`/`↓` o pegar en esa carpeta). **Doble clic** o `Enter` lo abre y pasa el foco al editor. `Ctrl+P` abre la paleta de búsqueda de archivos por nombre (`Ctrl+Shift+P` abre la de comandos). En carpetas, clic o `Enter` las expande o colapsan; `→` expande y `←` colapsa o sube a la carpeta padre.
- **Copiar, cortar y pegar**: `Ctrl+C`, `Ctrl+X`, `Ctrl+V` con el foco en el árbol. Pegar sobre un nombre que ya existe crea «nombre copia» (y «copia 2», etc.) sin preguntar; mover sobre uno existente pide confirmar el reemplazo. Una carpeta no se puede copiar ni mover dentro de sí misma.
- **Recargar**: el botón ↻ de la cabecera del árbol, `F5` con el foco en el árbol o «Recargar» en el menú del espacio vacío vuelven a listar el árbol completo desde disco (útil si algo cambió fuera y no se refleja); se conservan las carpetas expandidas, la selección y el scroll.
- **Filtrar y ocultar**. Escribe con el foco en el árbol para filtrar por nombre. Pulsa `Esc` para cerrar el filtro. En Ajustes › Árbol de archivos puedes definir **Patrones ocultos** como `node_modules, *.log`. AGCIA retira de la selección los elementos que queden ocultos.
- **Renombrar**: `F2`. **Nuevo archivo**: `Ctrl+N`. **Nueva carpeta**: desde el menú del clic derecho. **Eliminar**: `Supr`, siempre con confirmación. En carpetas de Windows el elemento va a la papelera; en carpetas de WSL se borra definitivamente (el aviso lo dice).
- **Clic derecho**: abre un menú con Copiar, Cortar, Pegar, Renombrar, Eliminar, Nuevo archivo y Nueva carpeta. Sobre un **archivo** (uno solo) el menú incluye también **Abrir con ▸**: un submenú con la aplicación predeterminada del sistema, las recomendadas para ese tipo de archivo y siempre «Elegir otra aplicación…» al final (abre el diálogo de Windows; cancelarlo no hace nada). Funciona con archivos de Windows y de WSL (`\\wsl.localhost\…`); si la distro está apagada, un aviso lo dice. Si pulsas sobre una fila ya seleccionada se conserva la selección y el menú actúa sobre todas (Copiar, Cortar, Pegar y «Eliminar N elementos»; Renombrar, Nuevo archivo y Nueva carpeta quedan desactivados); sobre una fila no seleccionada, la selección pasa a esa fila. Sobre el espacio vacío solo ofrece lo que actúa sobre la raíz (Pegar, Nuevo archivo, Nueva carpeta y Recargar). «Pegar» aparece desactivado si no hay nada copiado.
- **Arrastrar y soltar**: dentro del árbol, arrastrar un elemento a una carpeta lo **mueve**; con `Ctrl` pulsada al soltar, lo copia. Si arrastras una fila seleccionada se arrastra **toda la selección** (la etiqueta que acompaña al puntero dice «N elementos»); si arrastras una fila no seleccionada, la selección pasa a esa fila y solo se arrastra ella. Una carpeta solo se resalta como destino si admite el lote (no sobre uno de sus elementos ni sobre una carpeta que ya contiene todos). Arrastrar la selección a una terminal inserta las rutas de todos los elementos en una sola línea, sin pulsar Intro (hasta 256 rutas; si hay más, se insertan 256 y se avisa). Soltar fuera del árbol no hace nada. Desde el Explorador de Windows puedes arrastrar archivos al árbol: se **copian** a la carpeta bajo el cursor (o a la raíz si sueltas en vacío); con `Mayús` pulsada se mueven.
- **Con el Explorador y otras aplicaciones**: Copiar y Cortar en el árbol publican los archivos en el portapapeles de Windows, así que puedes pegarlos en el Explorador o en VS Code; y lo copiado en el Explorador se pega en el árbol con `Ctrl+V`, también entre proyectos de AGCIA y entre carpetas de Windows y de WSL.
- **Pegar una captura de pantalla**: con una imagen en el portapapeles (por ejemplo, un recorte con `Win+Shift+S`), `Ctrl+V` en el árbol crea un archivo `captura-AAAA-MM-DD-HHMMSS.png` en la carpeta seleccionada. Nunca sobrescribe otro archivo.
- **Archivos guardados que no aparecen**. Si un patrón de AGCIA oculta un archivo que acabas de crear, pegar o mover, el pie del árbol muestra el nombre y el patrón correspondiente.
- **Si renombras, mueves o eliminas el archivo abierto en el editor**, el editor se actualiza o se cierra; si tenía cambios sin guardar, te avisa y no los pierde.

- **Selección múltiple**: `Ctrl+clic` añade o quita una fila; `Mayús+clic` selecciona el rango desde el último punto de partida (con `Ctrl+Mayús+clic` se suma al conjunto); `Mayús+↑`/`Mayús+↓` extienden desde el teclado y `Ctrl+A` selecciona todo. `Esc` con varios seleccionados quita la selección. Las filas seleccionadas se resaltan (más tenue si el foco está fuera del árbol) y la selección es de cada pestaña. Si un archivo seleccionado desaparece o una carpeta se colapsa, esas filas salen de la selección. `Ctrl+C`, `Ctrl+X`, `Ctrl+V` y `Supr` actúan sobre **todas** las filas seleccionadas (si una carpeta y su contenido están seleccionados, solo cuenta la carpeta): eliminar pide **una sola** confirmación con el recuento y los primeros nombres, y un conflicto de nombres genera una sola pregunta. Al terminar, la selección pasa a los elementos resultantes en el destino; tras eliminar, el foco pasa a la fila siguiente (o la anterior) y queda un solo elemento seleccionado. Si en un lote algunos elementos fallan (por ejemplo, un archivo bloqueado), el resto se completa igualmente, aparece un único aviso «K de N completados; fallaron: nombre — motivo» (hasta 3 nombres) y los fallidos quedan seleccionados; nada se revierte. `F2` no hace nada con varias seleccionadas.

### Operaciones en bloque: límites y avisos

- **Qué cuenta como selección**: solo las filas visibles. `Ctrl+A` no baja a las carpetas colapsadas; si seleccionas una carpeta, copiarla, moverla, eliminarla o arrastrarla incluye todo su contenido (por eso, si una carpeta y algo de su interior están seleccionados, solo cuenta la carpeta).
- **Progreso y cancelación**: el lote corre en segundo plano y el árbol sigue respondiendo. El pie del árbol muestra el avance y un botón «Cancelar»: lo ya hecho se conserva, el resto no se toca y el aviso final dice «Cancelado: K de N completados».
- **Cortar y pegar entre proyectos** (incluso entre Windows y WSL): se copia el lote y solo se borra del origen lo que consta copiado; ante la duda, el origen se conserva. Los enlaces simbólicos de WSL no se copian a Windows (se avisa y, en ese caso, el origen se conserva).
- **Papelera**: en carpetas de Windows, eliminar un lote envía todo a la Papelera (con un solo aviso si alguno no pudo ir); en WSL se borra definitivamente, y el diálogo lo dice.
- **Con el helper antiguo** (anterior a la versión 1.4), un lote que falla a mitad se detiene: el aviso dice «K de N completados; se detuvo: …» y no se borra ningún origen al cortar. Reinstala el helper (ver «Solución de problemas») para que el resto del lote continúe tras un fallo.
- **Arrastrar a una terminal**: se insertan como mucho **256** rutas por soltar (si hay más, se avisa «256 de N rutas insertadas»). **Arrastrar al Explorador de Windows** copia todos los elementos seleccionados (nunca mueve) y solo empieza al sacar el puntero de la ventana de AGCIA; para mover o copiar con más control, usa `Ctrl+C` y pega en el Explorador.

Las teclas `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Supr`, `F2` y `F5` actúan **solo con el foco en el árbol**: en el terminal y en el editor siguen siendo de ese componente.

El ancho del árbol se cambia arrastrando el borde entre el árbol y la zona principal (mínimo 160 px, máximo la mitad de la ventana); un doble clic en el borde lo devuelve al ancho por defecto. Con el foco fuera del terminal, `Ctrl+Alt+←` y `Ctrl+Alt+→` mueven ese borde con el teclado (con `Shift` a pasos grandes). El ancho se recuerda entre sesiones.

## Portapapeles y arrastrar archivos a la terminal

**Pegar en una terminal** (`Ctrl+V`, `Ctrl+Shift+V`, `Shift+Insert` o «Pegar» del clic derecho) hace lo que corresponde según lo que haya en el portapapeles, con este orden de prioridad:

1. **Archivos** (copiados en el Explorador o en el árbol): se insertan sus rutas, entrecomilladas de forma segura.
2. **Texto**: se pega tal cual, con saltos de línea y caracteres no ASCII intactos. Si el texto tiene **2 o más líneas**, AGCIA abre el diálogo de confirmación **«Pegar N líneas»** con una vista previa antes de escribir nada, para evitar que un bloque multilínea se ejecute por error en un shell. Pulsa `Enter` (o «Pegar») para insertarlo **sin añadir Intro**, o `Esc` (o «Cancelar» o clic fuera) para descartar sin enviar nada. Bajo tmux, el indicador de *bracketed paste* del emulador exterior no refleja de forma fiable si el programa interno lo tiene activo, así que la confirmación multilínea se pide siempre mientras esté activada (solo en paneles sin tmux se omite automáticamente cuando el *bracketed paste* está activo). Puedes desactivarla en **Ajustes → Terminales → Confirmar pegado multilínea** (`paste_confirm = false` en `config.toml`).
3. **Imagen** (por ejemplo, un recorte de pantalla): AGCIA guarda un PNG temporal y escribe su ruta en la entrada **sin pulsar Enter**, para que `claude` lo adjunte (verás algo como `[Image #1]`). El PNG temporal vive en la carpeta temporal del usuario (`%TEMP%\agm-paste`) y se borra al cerrar AGCIA o pasadas 24 horas.

**`Ctrl+V` en Codex, Claude, Antigravity y OpenCode** pega desde Windows incluso en pantalla alterna. AGCIA comprueba el programa activo en tmux cada vez que pulsas el atajo, también si abriste el agente desde Bash. Si el portapapeles está vacío, verás un aviso. Si un lanzador personalizado oculta el nombre del agente, usa `Ctrl+Shift+V`.

**`Ctrl+V` en aplicaciones de pantalla completa (`vim`, `nano`, `less`)**: cuando la terminal está en modo de pantalla alterna (como `vim`, `nano` o `less`), `Ctrl+V` se envía directamente como `^V` a la aplicación (por ejemplo, para entrar en `-- VISUAL BLOCK --` en `vim`) en lugar de pegar el portapapeles de Windows. En un shell normal, `Ctrl+V` pega si hay algo pegable y, solo con el portapapeles vacío, envía `^V` (como readline). **`Ctrl+Shift+V`** y **`Shift+Insert`** pegan **siempre** (también dentro de `vim` o `nano`, y también pidiendo confirmación si el texto tiene varias líneas) y avisan si no hay nada en el portapapeles. En bash o vim también puedes usar `Ctrl+Q` para insertar el carácter siguiente o entrar en bloque visual.

**Arrastrar archivos a la terminal**: suelta uno o varios archivos del árbol sobre un panel de terminal (shell, `claude` u otro programa) y se escriben sus rutas en una sola línea, separadas por espacios, **sin Enter** y sin ejecutar nada. Las rutas se insertan **relativas a la carpeta actual (`cwd`) de ese panel** cuando el archivo está dentro de ella (por ejemplo, si hiciste `cd src` en esa terminal y sueltas `src/a.rs`, se inserta `a.rs`); si está fuera de la carpeta actual del panel (aunque esté dentro del proyecto) o si sueltas con `Mayús` pulsada, se inserta la **ruta absoluta**. Si la terminal no tiene tmux o el `cwd` no responde a tiempo, se toma la raíz del proyecto como referencia. También puedes soltar archivos desde el Explorador de Windows: `C:\Users\yo\a b.txt` se convierte en `/mnt/c/Users/yo/'a b.txt'` en terminales de WSL. Los nombres con espacios, comillas u otros caracteres raros se entrecomillan de forma segura. Si la terminal no tiene sesión viva, no se inserta nada y AGCIA lo avisa.

## Visor y editor

Un archivo abierto desde el árbol o la paleta se muestra **directamente en modo edición**, con el cursor listo para escribir. No hay paso previo de «solo lectura». Se abre en **solo lectura**, con un aviso claro, cuando no se puede editar: archivos binarios, archivos de más de 2 MiB, archivos de solo lectura en disco o con una codificación no soportada.

- **Guardar**: `Ctrl+S`. Si el archivo cambió en disco desde que lo abriste, el guardado te pregunta antes de sobrescribirlo. Los archivos que no son UTF-8 se editan como Windows-1252 (con aviso), y si los finales de línea están mezclados el guardado te avisa de que los normalizará.
- **Cerrar el visor**: la «×» de su cabecera. Si hay cambios sin guardar, AGCIA pregunta si guardar, descartar o cancelar. Abrir un archivo sin tocarlo no lo marca como modificado.
- **Cerrar una terminal** conserva el editor del proyecto, las selecciones y el historial de deshacer mientras quede otra terminal en la misma pestaña.
- **Cerrar o desacoplar una pestaña** revisa los archivos modificados de ese proyecto. Al cerrar la ventana se revisan los de todos los proyectos abiertos. Si hay varios, **Guardar todos** los procesa en orden, **Revisar** permite decidir archivo por archivo y **Cancelar** detiene el cierre. Un error de escritura o un conflicto interrumpe el guardado. Los cambios ya guardados permanecen en disco y los pendientes siguen disponibles en el editor.
- **Edición**: flechas, `Inicio`/`Fin`, `Ctrl` más flechas para ir por palabras, `Shift` para seleccionar, `Ctrl+A`, `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Ctrl+Z` (deshacer), `Ctrl+Y` o `Ctrl+Shift+Z` (rehacer), `Ctrl+Retroceso` y `Ctrl+Supr` (borrar la palabra anterior o la siguiente), `Tab` (inserta un tabulador). `Esc` quita la selección y, sin selección, devuelve el foco al terminal. Con una imagen en el portapapeles el editor no pega nada y te avisa (pégala en el árbol o en una terminal).
- **Solo lectura y `Ctrl+E`**: con el foco en el visor de solo lectura, `Ctrl+E` pasa a edición; en el editor, `Ctrl+E` vuelve a solo lectura. En el visor de solo lectura las flechas y `RePág`/`AvPág` desplazan el texto.
- **Resaltado de sintaxis**. El visor y el editor consultan el nombre, las extensiones compuestas y la primera línea del archivo. Por ejemplo, reconocen React con TypeScript, Vue, Svelte, Python, XML de Odoo, Kotlin, Gradle, Dart, Rust, C/C++, C#, SQL, PowerShell y scripts sin extensión con intérprete declarado. Para algunas plantillas usan una gramática cercana. Astro usa TSX, MDX usa Markdown, Blade usa PHP, y Razor y EJS usan HTML. Sin gramática se conserva el texto plano.
- **Ajuste de línea**: parte las líneas largas al ancho del editor, sin barra de desplazamiento horizontal. Viene activado por defecto en `.md`, `.txt` y archivos sin extensión, y desactivado en código. Se conmuta **por archivo** con `Alt+Shift+Z`, o con el comando **«Ajuste de línea»** de la paleta (`Ctrl+Shift+P`; solo aparece con un archivo abierto). Si quieres el ajuste por defecto también en código, pon `wrap_default_code = true` en `config.toml`, dentro de la carpeta de datos de AGCIA. Conmutar el ajuste conserva el cursor, la selección y la línea que estás leyendo. Con el ajuste, el número de línea solo aparece en la primera fila de cada línea.
  - *Nota sobre NVIDIA:* el overlay de NVIDIA (GeForce Experience) captura `Alt+Z` en todo el sistema y la tecla nunca llega a AGCIA. Por eso el atajo anunciado es `Alt+Shift+Z` (`Alt+Z` sigue funcionando si tu sistema no lo captura, pero ya no figura en la guía); también puedes desactivar el overlay o su atajo.
  - Con el foco en el árbol (por ejemplo, tras un clic simple que abre la vista previa), `Alt+Shift+Z` no hace nada: dale foco al editor primero.
- **Divisores**: el borde entre el visor/editor y la terminal se arrastra con el ratón (cada lado tiene un ancho mínimo; doble clic restablece la proporción) y se mueve con `Ctrl+Alt+←` / `Ctrl+Alt+→` cuando el foco no está en un terminal (con `Shift`, a pasos grandes). La proporción se recuerda por pestaña.
- **Cursor del ratón**: sobre el texto es la «I» de texto; sobre la cabecera, los bordes y los botones es una flecha.
- **Botones**: los controles (×, +, Guardar, Editar…) usan una superficie algo más clara que el resto, para que se distingan de un vistazo.
- **Color de git en la cabecera**: si el archivo tiene cambios, su nombre y una letra (M, U, A…) llevan el color de git (ver «Decoración de git»).

### Autocompletar código

Escribe dos caracteres o pulsa `Ctrl+Espacio` para pedir sugerencias. Por ejemplo, en un archivo `.tsx` de React, escribe `useSt` y pulsa `Tab` para completar `useState`. Después de un punto, AGCIA también reconoce miembros ya usados con el mismo nombre, como `cliente.guardar`, y propone opciones para objetos habituales como `console.` en JavaScript y `Modifier.` en Kotlin.

- Usa `↑` y `↓` para recorrer la lista. Un clic o `Tab` acepta la opción. `Esc` la cierra y `Ctrl+Z` deshace la inserción.
- `Intro` acepta si pediste la lista o escogiste una opción con las flechas. Cuando la lista aparece sola, `Intro` conserva el salto de línea. Con el cursor en medio de una palabra, `Ctrl+Espacio` permite sustituirla entera.
- En cualquier archivo editable, incluso sin gramática, se buscan identificadores cerca del cursor, en la cabecera y en hasta tres archivos abiertos en memoria del mismo proyecto y lenguaje. Se añaden palabras clave y nombres de API para los lenguajes y frameworks reconocidos por el nombre, las importaciones o el contenido.
- Todo se calcula localmente. Las sugerencias pueden incluir palabras de comentarios y nombres de APIs que tu versión no tenga. El editor no resuelve tipos ni instala dependencias. La lista se desactiva durante la composición de texto, con selecciones o con varios cursores.

### Buscar y reemplazar en el archivo

Con el foco en el editor, `Ctrl+F` abre la **banda de búsqueda**, `Ctrl+H` la abre con el campo de reemplazo y `Ctrl+G` pide una línea (`n` o `n:col`; un número mayor que el último lleva a la última línea). También están en la paleta (`Ctrl+Shift+P`: «Buscar en el archivo», «Buscar y reemplazar»).

- **Resultados**: todas las coincidencias visibles se resaltan y la banda muestra «n de N». Por defecto no distingue mayúsculas. Los botones **Aa** (distinguir mayúsculas), **ab** (palabra completa) y **.\*** (expresión regular) se pueden activar con el ratón.
- **Moverse**: `Intro` o `F3` van a la siguiente; `Mayús+Intro` o `Mayús+F3`, a la anterior; al llegar al final se da la vuelta. `Esc` cierra la banda y devuelve el foco al texto.
- **Reemplazar todo**: sustituye todas las coincidencias y avisa («N reemplazos»); se deshace con **un solo** `Ctrl+Z`. En modo regular se pueden usar `$1` o `${nombre}` para los grupos; en modo literal el `$` es un carácter más. Las coincidencias vacías (por ejemplo `^` o `$` solos) se ignoran, así que un reemplazo regular no puede insertar texto en posiciones vacías.
- **Expresión no válida**: la banda lo dice («Expresión no válida: …») con el campo en rojo y no hace nada más.
- **Con el foco en el terminal** estos atajos no actúan: la banda solo reacciona cuando el foco está en el editor (`Ctrl+F` en una terminal busca en su historial).
- **Limitaciones**: los campos de la banda solo admiten escribir al final (`Retroceso` y `Ctrl+Retroceso` borran; `←`/`→`/`Inicio`/`Fin` no mueven el cursor del campo) y `Ctrl+Z` actúa sobre el texto del editor, no sobre el campo. Pulsa `Esc` o haz clic en el texto para volver a él.

### Búsqueda en todo el proyecto

`Ctrl+Shift+F` (fuera del terminal) o el comando de la paleta abre la vista de **búsqueda en el proyecto**. Escribe el texto y pulsa `Intro`.

- **Resultados**: agrupados por archivo, con cabeceras plegables, número de línea y columna, el fragmento y la coincidencia resaltada. Llegan en tiempo real y la búsqueda se puede **cancelar**; lo ya recibido se conserva.
- **Abrir un resultado**: un clic abre el archivo en esa línea y columna **y marca la coincidencia**; `Alt+←` vuelve al sitio anterior.
- **Opciones**: **Aa**, **ab** y **.\*** como en la banda del archivo, más los campos *incluir* y *excluir* con patrones de archivo separados por `;` (por ejemplo `*.rs;*.md` o `big/**`).
- **Qué se busca**: se omiten por defecto `node_modules`, `target`, la carpeta de git, los archivos ocultos, los binarios y lo que ignore `.gitignore`. No sigue enlaces simbólicos.
- **Límite**: se muestran como máximo 5 000 coincidencias; si se supera, la vista lo indica («mostrando solo las primeras 5000: afina la búsqueda»).
- **Motor**: en proyectos de Windows y en WSL sin `rg` (ripgrep) se usa el recorrido propio de AGCIA; en WSL, si `rg` está instalado, lo usa el ayudante. Para buscar en un proyecto de WSL hace falta un ayudante reciente: con uno antiguo la vista avisa («Buscar requiere actualizar el helper…»); usa **Ayuda → Actualizar helper de WSL**.
- **No hay reemplazo global**: la vista solo busca. `Esc` o la «×» la cierran; al reabrirla conserva la última lista.

### Archivos abiertos: pestañas, historial y reabrir

Sobre el editor hay una **barra de pestañas de archivo**: cada archivo abierto conserva su cursor, su selección y su historial de deshacer al cambiar de uno a otro.

- **Cerrar**: la «×» de la pestaña, el clic central o `Ctrl+W` cierran el archivo activo (`Ctrl+Shift+W` sigue cerrando la pestaña del proyecto). Si tiene cambios, AGCIA pregunta antes; también al cerrar la ventana con un archivo modificado en segundo plano.
- **Historial de posiciones**: `Alt+←` y `Alt+→` retroceden y avanzan por los saltos (abrir otro archivo, un enlace, una línea o un resultado de búsqueda), con al menos 50 entradas; solo con el foco en el editor. El simple movimiento del cursor no cuenta como salto.
- **Reabrir**: `Alt+Shift+T` reabre el último archivo cerrado, con el cursor donde estaba (hasta 20; `Ctrl+Shift+T` sigue abriendo una carpeta). Con el foco en el terminal no actúa.
- **Se recuerdan** por proyecto al cerrar y abrir AGCIA (`state.json`). Renombrar o borrar un archivo desde el árbol actualiza o cierra su pestaña.

### Marcas de cambios de git (diff)

En el margen izquierdo del editor, junto a los números de línea, AGCIA marca lo que cambió respecto al último commit (`HEAD`): una barra verde para las líneas **añadidas**, una naranja para las **modificadas** y un triángulo rojo (▾) donde se **borraron** líneas.

- **Cuándo se calculan**: al abrir el archivo, al guardar, al recargarlo desde disco y cuando cambia `HEAD` o el índice de git. **No se actualizan mientras tecleas**: las marcas reflejan el último guardado.
- **Saltar entre cambios**: `Alt+F5` va al siguiente bloque y `Alt+Shift+F5` al anterior (da la vuelta).
- **Ver cambios**: el comando de la paleta «Ver cambios del archivo (diff)» abre el diff unificado (`@@`, líneas `+` y `-`) en solo lectura; `Esc` o «Volver» regresan al editor.
- **Sin marcas, sin error**: archivos fuera de git, sin seguimiento (nuevos), binarios, de más de 8 MiB, en el visor de solo lectura, fuera de la raíz del proyecto o si git no está disponible. En WSL hace falta un ayudante reciente; con uno antiguo simplemente no hay marcas. Las diferencias de final de línea (CRLF o LF) no cuentan como cambio. Si calcular el diff tarda demasiado (más de 250 ms) no se muestran marcas.

### Revisar los cambios Git del proyecto

En la paleta, elige **Revisar cambios Git del proyecto** para consultar el proyecto activo. Desde el Panel puedes abrir **Cambios Git** en la tarjeta del proyecto que te interesa. El nombre del proyecto identifica la revisión.

Puedes consultar lo que ya está preparado para el próximo commit, los cambios guardados en disco que quedan sin preparar y los archivos nuevos sin seguimiento. Un mismo archivo puede tener cambios preparados y sin preparar. La revisión es de solo lectura y muestra el estado de Git sin atribuir los cambios a un agente o a una conversación.

Pulsa `Tab` para pasar al archivo siguiente, `Mayús+Tab` para retroceder y usa las flechas para recorrer las diferencias. `F5` actualiza la revisión y `Esc` la cierra. Los cambios del editor pendientes de guardar aún no aparecen en Git.

Los archivos renombrados aparecen como una baja y un alta. La lista muestra hasta 2.000 archivos. Cada grupo de diferencias tiene un límite de 1 MiB y 20.000 líneas. Si aparece un aviso de revisión parcial, consulta también Git para ver el resto. Los archivos binarios se identifican sin mostrar su contenido como texto.

### Vista previa de Markdown

Con el foco en un archivo `.md` o `.markdown`, pulsa **`Ctrl+Shift+V`** o el icono del ojo. El documento interpretado ocupa todo el ancho del editor. Puedes desplazarte por él sin modificar el texto. Para ocultar también las terminales, usa el icono de maximizar o **`Ctrl+Shift+M`** con el editor enfocado.

- **Volver al código** con el icono de código o `Ctrl+Shift+V` conserva los cambios sin guardar. En la terminal, `Ctrl+Shift+V` sigue pegando.
- **Vista dividida** con el icono de dos columnas o `Alt+Shift+V` muestra el código y su resultado en paralelo. La vista previa se actualiza al escribir y sigue el desplazamiento del editor. Repite el atajo para volver a la lectura.
- **Enlaces**: un enlace a otro `.md` o archivo local lo abre en el editor; los enlaces no salen de la carpeta del archivo (uno con `..` que sale de ella no hace nada, sin error). Los enlaces web se abren en el navegador. Las imágenes locales se resuelven respecto a la carpeta del archivo.
- **Archivos grandes**: de la vista previa se muestra solo el primer MiB, y el panel lo avisa; la ventana no se bloquea.
- Al abrir un archivo que no es `.md` el panel se cierra.

### Edición asistida

Cada comando asistido se deshace con **un solo** `Ctrl+Z`; el lenguaje se detecta por la extensión del archivo.

- **Intro** conserva la sangría de la línea; tras `{` (o `(`, `[`) añade un nivel, y un `}` en una línea solo de sangría quita uno. Entre `{` y `}` abre el bloque expandido.
- **Comentar o descomentar**: `Ctrl+/` (en teclados donde `/` exige `Mayús`, como el español, también `Ctrl+Mayús+7`) actúa sobre la línea o las líneas seleccionadas con el comentario propio del lenguaje. En JSON y en tipos sin sintaxis de comentarios conocida avisa y no cambia nada.
- **Pares**: al escribir `(`, `[`, `{` o una comilla se inserta el cierre con el cursor dentro; escribir el cierre lo sobrescribe, `Retroceso` en un par vacío borra ambos y las comillas no emparejan pegadas a una letra. En Rust la comilla simple no empareja (por las vidas `'a`).
- **Mover líneas**: `Alt+↑` y `Alt+↓` intercambian la línea (o las seleccionadas) con la vecina; en los extremos no hacen nada.
- **Duplicar**: `Ctrl+Alt+Shift+↑` y `Ctrl+Alt+Shift+↓` duplican la línea o la selección encima o debajo. (`Alt+Shift+↑/↓` sigue moviendo el foco entre terminales.)
- Con el foco en el terminal estos atajos no actúan. Las combinaciones con AltGr siguen escribiendo texto.

### Varios cursores

- **`Ctrl+D`**: selecciona la palabra bajo el cursor y, al repetirlo, añade la siguiente aparición como otro cursor. **`Alt+Shift+L`** pone un cursor en todas las apariciones.
- **`Ctrl+clic`** añade un cursor en el punto pulsado (solo en el editor; en el terminal sigue abriendo enlaces). **`Alt+Shift+clic`** o arrastre crea cursores en columna (selección rectangular). `Alt+Intro` en la banda de búsqueda selecciona todas las coincidencias.
- Lo que escribes, borras o pegas va a todos los cursores, y las flechas, `Inicio` y `Fin` los mueven a todos. Un mismo `Ctrl+Z` revierte lo tecleado de corrido. Comentar, mover o duplicar con varios cursores también es un solo paso.
- `Esc` deja solo el cursor principal. Copiar y cortar unen las selecciones con un salto de línea. Deshacer deja un único cursor y la composición de texto (IME) descarta los cursores extra. `Ctrl+clic` sobre un cursor existente no lo quita.

### Barra de desplazamiento horizontal

Con el ajuste de línea desactivado (`Alt+Shift+Z`; viene activado por defecto en `.md`, `.txt` y archivos sin extensión) aparece, abajo, una **barra horizontal** si hay líneas más anchas que la vista. Arrastra el pulgar o haz clic en el carril (salta una página) para moverte a los lados sin cambiar la posición vertical; `Mayús+rueda` también desplaza en horizontal, en el editor y en el visor. Con el ajuste de línea activado no hay barra y `Mayús+rueda` sigue desplazando en vertical. Al escribir, el editor desplaza solo para que el cursor quede visible; en vista dividida de Markdown la barra ocupa solo la columna del código. Cada pestaña de archivo recuerda su desplazamiento. El largo se calcula por caracteres, así que con muchos tabuladores o caracteres anchos la barra puede quedarse algo corta.

### Cambios hechos fuera de AGCIA

Si otro programa (por ejemplo, `claude` en una terminal) modifica en disco un archivo que tienes abierto, AGCIA lo detecta sin sondeo, aprovechando los avisos que ya recibe el árbol:

- **Sin cambios tuyos sin guardar**: el contenido se **recarga solo** en menos de un segundo, sin perder el foco y conservando el cursor y la posición de lectura (la misma línea; si el archivo se acortó, la última). La recarga es silenciosa y **se puede deshacer**: `Ctrl+Z` devuelve el texto anterior (el documento queda entonces como modificado, y guardar sobrescribe el disco con ese texto, sin falso conflicto). Varias recargas seguidas se deshacen de una en una.
- **Con cambios tuyos sin guardar.** La banda «El archivo cambió en disco» ofrece **Comparar**, **Recargar (descartar mis cambios)** y **Mantener los míos**. Recargar sustituye el texto del editor y vacía el historial de deshacer. Mantener oculta la banda hasta el siguiente cambio externo. Si después guardas, AGCIA te pide confirmación antes de sobrescribir.
- **Archivo borrado o renombrado desde fuera**: aparece una banda amarilla bajo la cabecera: «Borrado en disco · Guardar lo recrea» si estás editando, o solo «Borrado en disco» en el visor de solo lectura. El texto se conserva y `Ctrl+S` vuelve a crear el archivo (en solo lectura no hay nada que guardar: cierra el visor). Si el archivo reaparece enseguida (como hacen los programas que guardan escribiendo un temporal y renombrándolo), se trata como un cambio y no como un borrado. Lo que borras o renombras desde el propio árbol de AGCIA sigue su lógica normal y no muestra este aviso.
- Guardar desde AGCIA nunca dispara una recarga ni la banda. Los archivos de más de 2 MiB abiertos en solo lectura también se recargan.

#### Comparar antes de resolver un conflicto

Pulsa `F5` en el editor cuando veas la banda de cambio externo o elige **Comparar** en el aviso de conflicto al guardar. La comparación es de solo lectura. Las líneas con `−` corresponden al disco y las líneas con `+` al texto que tienes en el editor. Usa las flechas, `RePág`, `AvPág`, `Inicio` y `Fin` para recorrer las diferencias.

`Esc` vuelve al aviso anterior con la selección, los cambios y el historial de deshacer intactos. En el aviso de guardado, **Cancelar** conserva las dos versiones, **Recargar** acepta la del disco y **Sobrescribir** guarda la del editor. Si el archivo vuelve a cambiar después de compararlo, revisa la nueva versión antes de resolver el conflicto.
- **Límites de los avisos**. Fuera del proyecto o cuando se supera el límite de 8000 carpetas vigiladas, algunos cambios pueden pasar inadvertidos. Al volver a enfocar el visor, AGCIA comprueba el archivo abierto.

### Imágenes

Los archivos **png, jpg/jpeg, gif, webp, bmp, ico y svg** se abren en el visor como **imagen** (con doble clic, `Enter`, la paleta, `Ctrl+P` o la vista previa del clic simple), tanto en proyectos de WSL como de Windows. Una imagen nunca entra en modo edición: no hay cursor de texto ni nada que guardar.

- **Cabecera**: nombre, icono y color de git del archivo, dimensiones en píxeles y tamaño (por ejemplo «1920×1080 · 1,2 MB»), el porcentaje de zoom y los botones **Ajustar**, **100 %**, **−** y **+**. Si la imagen es mayor de lo que admite la tarjeta gráfica se muestra reducida y la cabecera lo dice («mostrada a 8192×4096»).
- **Zoom**: por defecto la imagen se **ajusta** a la vista (sin ampliarla por encima de su tamaño). Con el foco en la imagen (haz clic en ella), `+` y `-` amplían o reducen (entre el 10 % y el 800 %), `0` vuelve a ajustar y `1` la muestra al 100 % (un píxel de la imagen por píxel de la pantalla). `Ctrl+rueda` amplía o reduce alrededor del puntero.
- **Desplazamiento**: si la imagen no cabe, arrástrala con el ratón, usa la rueda (con `Shift`, a los lados) o las barras de desplazamiento, que aquí aparecen en los dos ejes. Si cabe, se ve centrada.
- **Transparencias**: se ven sobre un fondo ajedrezado.
- **Animaciones**: de los GIF y WebP animados se muestra el primer fotograma. Los SVG se dibujan sin ejecutar scripts ni cargar nada externo. tif, tiff y avif se tratan como archivos binarios.
- **Carga**: las imágenes grandes se leen y decodifican en segundo plano («Cargando…») sin bloquear la ventana. No se muestran las de más de 50 MB o de más de 100 megapíxeles; en su lugar aparece un aviso con el tamaño y los botones **Abrir como texto** y **Mostrar en el árbol**.
- **Errores**: un archivo dañado, incompleto o que no es realmente una imagen muestra «No se puede mostrar esta imagen: …» con el motivo y el botón **Abrir como texto**.
- **Cambios desde fuera**: si otro programa sobrescribe la imagen, se recarga sola (sin banda) y conserva el zoom; si la borra, aparece la banda «Borrado en disco».

## Desarrollo Android

Abre la carpeta que contiene `settings.gradle` o `settings.gradle.kts`. Elige **Archivo → Desarrollo Android** o pulsa `Ctrl+Shift+P`, busca **Android** y pulsa `Enter`. Comprueba primero la ruta y el entorno que aparecen en el panel. Si tu repositorio tiene una subcarpeta `android` con su propio proyecto Gradle, abre esa subcarpeta como proyecto.

### Comprobar el entorno

- **Proyecto en Windows.** Usa el SDK y el JDK de Windows y comprueba que exista `gradlew.bat` en la raíz.
- **Proyecto en WSL.** Instala el SDK y el JDK de Linux dentro de la distribución del proyecto. Comprueba que `./gradlew` tenga permiso de ejecución. ADB y el emulador se gestionan desde Windows en ambos casos.
- **Herramientas de Windows.** En el SDK Manager de Android Studio puedes instalar Android SDK Platform-Tools y Android Emulator. En Device Manager puedes crear un dispositivo virtual (AVD). Si falla la aceleración, revisa la virtualización y Windows Hypervisor Platform.

Una comprobación correcta indica que AGCIA encontró el componente. La compatibilidad de versiones y las dependencias de cada proyecto se comprueban al compilar. El diagnóstico no ejecuta el wrapper ni instala componentes. La consulta de dispositivos puede iniciar el servidor local de ADB.

### Perfiles y dispositivos

Un perfil AVD guardado puede aparecer aunque el emulador esté apagado. En la lista de ADB identifica cada dispositivo por su número de serie. `device` indica conexión con ADB, aunque Android todavía podría estar arrancando. Ante `unauthorized`, desbloquea el teléfono y revisa la autorización de depuración del PC. Ante `offline`, comprueba la conexión y vuelve a consultar.

Pulsa **Actualizar** después de conectar un teléfono, crear un perfil o corregir el entorno. Pulsa **Esc** para cerrar. AGCIA consulta Android al abrir el panel y al actualizarlo. No mantiene un sondeo periódico en segundo plano.

### Iniciar un emulador

En **Emuladores**, busca el nombre del perfil en **Perfiles virtuales (AVD)** y pulsa **Iniciar…**. Revisa el nombre antes de confirmar. El emulador se abre en su propia ventana de Windows. AGCIA comprueba la aceleración, busca el perfil entre los emuladores activos y verifica en su misma serie que Android terminó de arrancar. Si la espera vence, revisa la ventana del emulador antes de reintentar.

Cerrar el panel mantiene el emulador en marcha. Puedes cerrarlo desde su propia ventana. Para ver los cambios en la lista de ADB, pulsa **Actualizar**.

### Gestionar perfiles y usar la pantalla incrustada

En **Emuladores** elige una imagen de sistema instalada y una configuración de teléfono o tableta. Usa el nombre generado o escribe uno con el prefijo `AGCIA_`. Revisa la memoria, CPU y resolución antes de crear el dispositivo. Si no hay imágenes disponibles, instala una desde SDK Manager y actualiza. Para cambiar la configuración de un perfil creado por AGCIA, primero detenlo. **Archivar** retira el perfil de la lista y conserva sus datos. Los perfiles creados en Android Studio permanecen bajo su gestión.

En **Ejecutar**, selecciona una serie `emulator-…` y pulsa **Ver pantalla del emulador**. Puedes pulsar y arrastrar sobre la imagen, usar los controles de navegación y cambiar el tamaño de la superficie. El teclado se activa expresamente. Suéltalo con `Mayús+Esc`. Para caracteres especiales utiliza el teclado de Android en pantalla.

La vista refleja la ventana del emulador mediante ADB a un máximo de tres capturas por segundo. Para animaciones fluidas usa directamente la ventana externa. Ocultar la pantalla, cambiar de proyecto o cerrar el panel interrumpe las capturas. **Entorno** reúne las comprobaciones de herramientas y destinos.

### Compilar y probar

Estas acciones usan el Gradle Wrapper de la raíz. No requieren un teléfono ni un emulador conectado.

| Acción | Tarea de Gradle | Resultado esperado |
| --- | --- | --- |
| **Compilar debug** | `assembleDebug` | Compila la variante de depuración. En un proyecto con módulo `app` la APK suele quedar en `app/build/outputs/apk/debug/`. |
| **Pruebas unitarias** | `testDebugUnitTest` | Ejecuta pruebas locales de la variante debug. Comprueba si Gradle encontró pruebas o informó `NO-SOURCE`. |

Revisa la carpeta, el entorno y el comando. **Confirma únicamente si confías en el proyecto.** El wrapper, los complementos y los scripts de Gradle ejecutan código con tus permisos y pueden descargar dependencias. Pulsa **Confirmar** o `Ctrl+Enter` para empezar. Antes de iniciar, puedes cancelar con `Esc`. Cambiar de proyecto anula la confirmación pendiente.

En Windows, si la ruta del proyecto o del JDK (`JAVA_HOME`) contiene `&` o `^`, AGCIA bloquea la ejecución porque `gradlew.bat` puede interpretar esos caracteres como parte de una orden. Usa una carpeta sin esos caracteres y vuelve a abrirla. Los espacios sí se admiten. Para el proceso de compilación, AGCIA puede completar `JAVA_HOME` y `ANDROID_HOME` con las ubicaciones detectadas cuando están vacías.

Tras confirmar puedes seguir usando tus terminales y agentes. Vuelve al panel Android del mismo proyecto para revisar el resultado y el tramo final de la salida. Si el proyecto usa variantes personalizadas, consulta las tareas disponibles en su documentación. Para instalar, usa **Ejecutar en Android** en el mismo panel.

### Instalar, ejecutar y consultar Logcat

1. Si aún no hay APK, pulsa **Compilar debug**. Si la generaste en una terminal o con un agente, pulsa **Actualizar**. AGCIA lee las salidas de Gradle en `build/outputs/apk` y distingue módulos y variantes mediante `output-metadata.json`. Elige la variante exacta, por ejemplo `:app` y `pilotDebug`.
2. Inicia un emulador o conecta tu teléfono con depuración USB. Selecciona su serie en estado `device`. Revisa proyecto, variante, paquete, ruta y serie antes de confirmar.
3. **Instalar** usa la APK elegida y conserva los datos en una actualización compatible. **Instalar y abrir** también inicia la aplicación. **Abrir sin instalar** usa la versión que ya está en el destino. **Compilar y ejecutar** vuelve a ejecutar las tareas de esa variante y exige un artefacto regenerado antes de instalar y abrir. Si falla la firma o la versión, comprueba que has elegido la variante correcta. AGCIA no desinstala ni fuerza una versión anterior.
4. Con la aplicación abierta, elige **Logcat en vivo** o **Logcat · solo errores**. El registro corresponde al proceso del paquete en esa serie. La captura termina al detenerla, cambiar de proyecto, cerrar el panel o alcanzar 120 segundos o 2 MiB. Si la aplicación se reinicia, inicia otra captura.
5. **Detener** interrumpe el trabajo en curso. Si el dispositivo ya recibió una instalación, verifica su estado antes de repetir. Los módulos con `projectDir` personalizado y las instalaciones de APK divididas pueden necesitar una tarea propia desde la terminal.

### Depurar Kotlin y Java

Abre el archivo y sitúa el cursor en una línea ejecutable. En **Ejecutar** compila, instala y abre una variante depurable. En **Depurar** pulsa **Buscar proceso**, revisa la serie, el paquete y el PID y confirma. Necesitas un JDK de Windows con `bin/jdb.exe`, una única APK instalada del mismo contenido y un dispositivo que permita JDWP y `sha256sum`.

Pulsa **Punto en línea activa del editor**. Consulta en la consola si se ha aceptado, diferido o rechazado. Para clases anidadas o nombres generados, copia el nombre JVM completo y usa **Clase JVM del portapapeles** antes de añadir el punto. Puedes ir al origen, desactivar o quitar un punto. Cuando se detenga, consulta **Pila** y **Variables**, entra en la llamada, salta una línea, sal del método o continúa. La información disponible depende de los símbolos de la compilación.

Guarda y vuelve a compilar e instalar si editas el origen. La comprobación de las fuentes con puntos activos usa su fecha de modificación, por lo que no detecta cambios que conservan una fecha anterior. Al desconectar, cerrar el panel o salir de la sección se detiene la sesión y se retira la redirección temporal de ADB. La duración máxima es de dos horas.

### Vista previa de Jetpack Compose

1. Genera la APK debug del módulo, pulsa **Actualizar** y selecciona la variante y una serie de emulador en **Ejecutar**. El proyecto debe incluir `androidx.compose.ui:ui-tooling` en la configuración de depuración y su `PreviewActivity` de AndroidX en el manifiesto combinado.
2. En **Compose** descubre las funciones del módulo. Usa funciones Kotlin de nivel superior, sin argumentos, con `@Preview` y `@Composable`. Si usas proveedores de parámetros o funciones dentro de clases, crea una función de vista previa sin argumentos en el archivo. **Ir a fuente** abre la línea de la declaración.
3. Guarda los cambios y confirma la compilación, instalación y reinicio de la app seleccionada en ese AVD. Se ejecuta código del proyecto. La pantalla integrada muestra lo que ocurre en el emulador, incluidos posibles errores. Usa Logcat si la app se cierra. **Detener** cancela el trabajo en curso. Cuando la actividad esté abierta, pulsa **Atrás** para salir. Cerrar el panel detiene la captura y conserva el emulador.
4. Cambia de función o guarda tus modificaciones y repite la compilación para actualizar. Para probar otra pantalla, idioma o tema, cambia de perfil o ajusta el emulador. Los parámetros visuales de la anotación no se aplican automáticamente al ejecutar la función en el AVD. Puedes envolver el componente en el tema que quieras probar.

## AGCIA Remote

En Windows abre la pestaña del proyecto WSL y elige **Archivo → AGCIA Remote**. También puedes buscar «AGCIA Remote» en la paleta con `Ctrl+Shift+P`. Actualiza el ayudante desde **Ayuda → Actualizar helper de WSL** antes de usar funciones nuevas. La ventana se inicia con el acceso desactivado. Elige un solo modo de Remote a la vez.

### Espacio de trabajo del PC

Requiere Desktop y ayudante de la historia 203, además de una APK compatible con el protocolo v2. Si tienes la APK piloto, elige **Usar piloto temporal de Codex** y sigue las instrucciones del apartado siguiente.

1. Conecta ambos equipos a Tailscale. El PC requiere MagicDNS, HTTPS y permiso para Serve. Si Serve ya tiene rutas, AGCIA conserva esa configuración y cancela el inicio. Pulsa **Buscar Android** y selecciona tu teléfono. El proyecto actual determina la distribución de WSL donde se guarda el vínculo.
2. Revisarás todas las pestañas de proyectos de la ventana, incluidas las que abras más adelante. Habilita solo lo que necesites. Puedes permitir explorar y leer archivos de texto, abrir recientes y favoritos, consultar pantallas de terminal y escribir en ellas. **Escribir permite ejecutar comandos con tus privilegios**, incluso fuera del proyecto. La lectura puede revelar información confidencial. Usa una carpeta de prueba para empezar.
3. Si quieres que Desktop reintente tras un corte de red del PC, marca **Reintentar si el PC pierde Tailscale**. Pulsa **Activar acceso privado**. Para la primera conexión, pulsa **Generar QR de un solo uso** y escanéalo en la app. El QR dura un minuto. Confirma en el móvil, compara las dos huellas, la solicitud y los permisos, marca la comprobación y pulsa **Autorizar vínculo**. Si algo difiere, rechaza la petición.
4. Pulsa **Cerrar** para seguir trabajando. La banda de Remote indica el estado y permite volver a administrar el acceso desde cualquier pestaña. El móvil consulta el contenido guardado de los archivos y muestra las terminales existentes, incluida la pantalla de Codex. Al abrir un favorito se usa el flujo normal del PC.
5. Si desactivas Tailscale en el teléfono, vuelve a encenderlo y abre la app. Con Desktop activo se verifica de nuevo la identidad sin pedir otro QR. Al perder la conexión, revisa la pantalla antes de repetir cualquier comando sin acuse. Una ejecución ya iniciada puede continuar en el PC.
6. **Pausar** o salir de Desktop conserva el vínculo sin vencimiento. Para volver a servir tras una pausa o un reinicio, elige la misma distribución, el mismo teléfono y los permisos originales y activa el acceso privado. Para retirar el alta, utiliza **Revocar** o **Revocar vínculo guardado** con el servicio apagado. Comprueba la distribución antes de confirmar. Para cambiar de teléfono o ampliar permisos, revoca y vuelve a emparejar.

### Piloto temporal de Codex

Selecciona **Usar piloto temporal de Codex** al final de la configuración de Remote. Mantén el panel abierto durante la sesión. Al cerrarlo, cambiar de proyecto o salir de AGCIA se retira el acceso.

1. Conecta Windows y el teléfono Android a la misma red de Tailscale. El PC necesita MagicDNS, HTTPS y permiso para usar Serve. Si Serve ya tiene rutas, el panel conserva su configuración y no inicia otra.
2. Pulsa **Buscar Android**, elige el teléfono y comprueba la carpeta. La lectura es el permiso inicial. Habilita **Envío de instrucciones** y **Decisiones de Codex** solo si los necesitas. Con el envío activo puedes marcar **Compartir respuesta final de Codex**. Es opcional y permite que el teléfono lea el último resultado del hilo temporal, que podría contener información privada. Las acciones requieren Codex CLI 0.180.0 en `~/.local/bin/codex` dentro de esa distribución. Empieza con una carpeta de prueba sin información privada.
3. Pulsa **Activar HTTPS privado**. En **AGCIA · Codex piloto** introduce el origen HTTPS que ves en el PC. Pulsa **Comprobar antes de generar el QR** y abre el escáner. Genera el QR desde el panel y escanéalo en el plazo de un minuto. Evita capturas.
4. Solicita en Android los permisos que habilitaste. Compara en ambas pantallas el proyecto, las huellas del PC y del teléfono, el identificador y los permisos. Si coinciden, marca la casilla de comprobación y pulsa **Autorizar vínculo**. Confirma en Android. Si algo difiere, rechaza la solicitud.
5. El vínculo temporal dura hasta cinco minutos. Puedes consultar la actividad y revocar desde el panel. Para repetir con la APK 0.3.0, inicia otra preparación y genera un código nuevo.

Compartir el resultado requiere una APK compatible y el ayudante actualizado. Solo se ofrece texto si Codex identifica una respuesta final del turno completado. Al enviar otra instrucción o finalizar el vínculo se descarta la respuesta.

El piloto abre un hilo temporal de Codex independiente de tus terminales. Las instrucciones pueden consumir cuota y enviar datos al proveedor. Revisa el comando y el directorio antes de aprobar una ejecución, que puede salir del entorno de solo lectura. Si se pierde la conexión, consulta el recibo antes de volver a enviar. Revocar cierra el acceso y no deshace acciones anteriores.

### Volver sin escanear otro QR

Requiere Desktop 198, el ayudante correspondiente y una APK compatible. La APK 0.3.0 todavía usa el vínculo temporal.

1. Habilita **Envío de instrucciones** y marca **Recordar teléfono hasta 8 h** antes de activar HTTPS. Completa el vínculo por QR. Acepta también en Android y verifica el tiempo restante en el panel. Solo se recuerda un teléfono por usuario de la distribución WSL.
2. Mantén el panel abierto para conservar el hilo. Cuando venzan los cinco minutos, desbloquea Android y solicita volver. El plazo original de ocho horas sigue corriendo. Si eliges seguir un turno, el teléfono puede consultar solo su estado durante dos horas como máximo. Para leer la respuesta o actuar hace falta acceso interactivo.
3. Cerrar Remote detiene el hilo y el seguimiento. Si la autorización sigue vigente, vuelve a elegir el mismo proyecto, teléfono y origen. Marca los permisos concedidos al móvil, incluidas las decisiones solo si se concedieron, y la casilla para recordar. Activa HTTPS y pulsa **Reactivar sin QR**. El panel verificará la autorización y mostrará el tiempo restante. Al volver desde Android se abre un hilo nuevo.
4. Para retirar también la autorización, pulsa **Revocar y olvidar** con el vínculo activo o **Olvidar teléfono…** y **Confirmar olvido** en la preparación, incluso sin red. Esta última opción afecta al único teléfono recordado en esa distribución, aunque pertenezca a otro proyecto.

## Panel de sesiones y permisos

La pestaña fija **Panel** (la primera) muestra una tarjeta por cada proyecto abierto con el estado de sus sesiones de agentes: trabajando, esperando un permiso, esperando respuesta, terminado (esperando entrada) o con error. Se alimenta de los *hooks* oficiales de los agentes soportados (instalados por el ayudante de AGCIA en WSL), sin sondeo oculto y sin leer la pantalla de la terminal.

- Con `↑` y `↓` eliges una sesión y con `Enter` (o «Ir al terminal ›») vas a su terminal.
- Cuando una sesión pide un permiso, la tarjeta muestra qué quiere ejecutar con los botones **Permitir** y **Denegar**; puedes responder desde el Panel sin cambiar de pestaña. Si el permiso no se puede responder desde aquí, la tarjeta dice «Responde en el terminal».
- Las sesiones que corren **fuera de los proyectos abiertos** aparecen en la sección «Fuera de los proyectos abiertos». Puedes abrir su carpeta con «Abrir carpeta ›» o descartar la fila con «Descartar» (descartar solo oculta la fila en AGCIA; no toca la sesión del agente).
- Un permiso que expiró o se resolvió en el TUI deja de aparecer como pendiente en menos de un minuto; uno antiguo sin respuesta posible se degrada solo.
- Cuando una sesión pasa a esperar, Windows muestra una notificación; un clic en ella te lleva al Panel o a su terminal.
- Si el ayudante de WSL no está instalado, o faltan los hooks, el Panel lo explica con la acción a seguir (ver «Solución de problemas»). «Actualizar» fuerza una nueva consulta.

### Monitor de agentes

En **Panel**, pulsa **Monitor de agentes** o la tecla `M`. El mosaico ocupa el área de trabajo y se adapta a las sesiones abiertas y al tamaño de la ventana. Cada recuadro identifica el agente, el proyecto y la terminal. También aparecen los agentes que esperan una respuesta o un permiso.

- Haz clic en la terminal para **escribir directamente en el mosaico**. La terminal elegida se ajusta a su recuadro y se distingue por el borde y el icono de terminal. Puedes usar `Ctrl+Shift+V` para pegar y `Enter` para enviar. Para cambiar de agente, haz clic en otra terminal.
- Pulsa el **ojo** de la cabecera para ocultarla. Su proceso sigue funcionando. Al ocultar la terminal activa se retira el foco hasta que elijas otra.
- Pulsa **Terminales** arriba a la derecha para desplegar la lista de todas las sesiones. El contador indica cuántas están visibles del total. El **ojo tachado** recupera una terminal oculta. Si ocultas todas, también puedes pulsar **Mostrar todas**. La selección de visibilidad se conserva al salir y volver en la misma ventana mientras siga viva esa terminal.
- El nombre del proyecto y el de la terminal aparecen en la cabecera y en la lista. Si se repiten, se distinguen por un número. Pasa el puntero por el nombre para ver la ruta completa.
- Para abrir enlaces a archivos o carpetas locales con `Ctrl+clic`, usa la terminal desde la pestaña de su proyecto. Así evitas abrirlos en el editor de otro proyecto.
- Para volver, pulsa **Panel**. Mientras una terminal tenga el foco, `M` y `Esc` funcionan dentro de ella. Sin una terminal activa, ambas teclas vuelven al Panel.

El monitor muestra las terminales de esta ventana de AGCIA. También reconoce agentes iniciados desde una consola cuando su ejecutable se identifica en primer plano. La detección se actualiza aproximadamente cada tres segundos mientras el monitor está visible. Las sesiones externas sin terminal en AGCIA quedan fuera del mosaico.

### Ir a la siguiente sesión que requiere atención

En el Panel pulsa **Siguiente sesión pendiente** o abre la paleta y busca **Ir a la siguiente sesión que requiere atención**. El recorrido empieza por los permisos pendientes, sigue con los errores y después con las preguntas. Al repetir la acción se avanza entre las sesiones pendientes y se vuelve al principio.

AGCIA usa los eventos y estados comunicados por el proveedor. Una sesión en reposo queda fuera del recorrido. Los eventos repetidos de una conversación ocupan un solo lugar. Si no hay sesiones pendientes o no se puede identificar con certeza la terminal de destino, se conserva el foco y aparece un aviso. Ir a una sesión deja en tus manos la respuesta al permiso o a la pregunta.

### Contexto y tokens en vivo

Cada fila de sesión muestra a la derecha el uso de **contexto** de la conversación (`Contexto 42 %`, o el número de tokens cuando la ventana del modelo no se conoce) calculado localmente a partir de la transcripción sin leer tu texto y actualizado por eventos de hooks y al abrir el Panel (sin sondeo en reposo).

- Si aún no hay datos o el proveedor no los expone, aparece **`Contexto n/d`**. Si el dato corresponde a una lectura anterior pendiente de actualizarse, aparece con la marca **`(antiguo)`**.
- Cuando la ocupación alcanza o supera el **80 %**, la fila muestra el aviso **`⚠`** junto al porcentaje en el color de advertencia del tema, para que decidas cuándo compactar o abrir una sesión nueva.

### Proveedores de agentes: Claude, Antigravity, Codex, OpenCode y Gemini

Cada fila lleva una etiqueta con el nombre y el punto de color propio del proveedor: **Claude**, **Antigravity** (`agy`), **Codex** (`codex`), **OpenCode** (`opencode`) y **Gemini** (`gemini`).

- **Instalar hooks**: desde **Ayuda → Instalar hooks (Claude, Antigravity, Codex, Gemini y OpenCode)**, desde la paleta o ejecutando `~/.local/bin/agm-helper install-hooks --all` en WSL, AGCIA registra sus hooks en:
  - Claude Code (`~/.claude/settings.json`),
  - Antigravity (`~/.gemini/config/hooks.json`, bajo la clave `"agcia"`),
  - Gemini CLI (`~/.gemini/settings.json`),
  - Codex CLI (`~/.codex/config.toml`, configurando `notify` solo si no tienes ya un `notify` propio),
  - OpenCode (`~/.config/opencode/plugins/agcia-hooks.js`).
  Antes de modificar cada archivo existente deja una copia de seguridad `.agm-bak` y nunca pisa tus propios hooks.
- **Estado degradado sin hooks**: si abres `codex`, `opencode`, `gemini` u otro agente en una terminal sin hooks activos (por ejemplo, sin configurar `notify` en Codex ni el plugin en OpenCode), al abrir o pulsar **Actualizar** en el Panel aparece igualmente en estado **`◐ en ejecución`** con la marca **`· sin hooks`** y su contexto en `n/d`.
- **Fin de turno de Codex.** Si usas Codex CLI sin `notify` y aparece el resumen `Worked for …` junto a la entrada, el Panel muestra **Terminado** aunque Codex siga abierto. Al iniciar otra respuesta, la sesión vuelve a figurar en ejecución. El proyecto puede seguir trabajando si hay otra sesión activa. Esta detección visual no confirma el envío de mensajes de la cola.
- **Permisos de comandos de Codex.** Cuando Codex CLI muestra su diálogo de confirmación en una terminal de AGCIA, el Panel indica **Esperando permiso** incluso sin `notify`. Haz clic en la fila o en el aviso de Windows para ir a esa terminal. Revisa el comando y responde allí. El aviso se retira cuando desaparece el diálogo.
- **Reanudación por identificador.** Claude y Antigravity aceptan `--resume <id>`, Codex usa `codex resume <id>` y OpenCode usa `opencode --session <id>`. Gemini CLI carece de reanudación por identificador. Si configuraste un comando con un selector de sesión propio, al recuperar un panel AGCIA usa el ejecutable con el identificador guardado y omite las demás opciones. Los comandos de shell complejos pueden impedir la reanudación automática.

### Historial de sesiones y reanudar (`Ctrl+Shift+A`)

Pulsa **`Ctrl+Shift+A`** desde cualquier sitio (o elige **Historial de sesiones (reanudar)** en la paleta o el botón **Historial** en la tarjeta del proyecto del Panel) para abrir el selector de sesiones pasadas del proyecto activo.

- **Lista privada y bajo demanda**: el ayudante lee solo metadatos locales (título, proveedor, fecha y número de mensajes contado de forma perezosa para las filas visibles); no guarda ni registra el contenido de tus conversaciones. Si la consulta falla, muestra el motivo con el botón **Reintentar**.
- **Historial de Codex**. AGCIA busca las sesiones de la carpeta elegida antes de aplicar el límite de resultados. El aviso **Historial parcial** aparece cuando hay más sesiones de las que caben en la lista o cuando el helper no pudo leer parte del historial.
- **Buscar y filtrar**: escribe para filtrar por título, identificador o proveedor; pulsa **`Tab`** para ciclar el rango de fechas (**Todas**, **24 h**, **7 d**, **30 d**). Muévete con `↑`/`↓`, `RePág`/`AvPág`, `Inicio`/`Fin`.
- **Reanudar en un panel nuevo.** Pulsa `Enter` o haz clic en **Reanudar** para abrir la conversación elegida sin tocar las sesiones abiertas. AGCIA recuerda el identificador validado para ese panel. Si el proveedor ya no ofrece la conversación, se conserva la referencia y puedes elegir otra desde el historial.

### Enviar a varias sesiones (`Ctrl+Shift+Q`) y cola de prompts

Desde el Panel puedes enviar un mismo prompt a varias sesiones a la vez o dejar prompts en cola por sesión para que se despachen solos cuando el agente termine su turno.

- **Enviar a varias sesiones (`Ctrl+Shift+Q`)**: marca las sesiones que quieras con las **casillas** del Panel y pulsa **Enviar a…** en la barra superior (o pulsa `Ctrl+Shift+Q` desde cualquier foco, o el comando de la paleta «Enviar prompt a varias sesiones…»). Escribe el prompt (puedes revisar la vista previa) y pasa a la confirmación, que muestra el recuento exacto antes de escribir nada:
  - Al pulsar `Intro`, AGCIA comprueba que la conversación esté **esperando entrada**, sin permisos pendientes, y que el proceso, la carpeta y la terminal sigan coincidiendo. Si falta una asociación verificable, por ejemplo en Gemini sin identificador de proceso, se bloquea la entrega.
  - Las sesiones que están **trabajando** o esperan un permiso pasan a su **cola** para entregarse cuando queden libres.
  - Las que no están operables se omiten con el motivo.
  - Si la comprobación falla, el texto sigue disponible en el diálogo. Si AGCIA guarda un borrador después de confirmar, vuelve a abrir **Enviar a…** con `Ctrl+Shift+Q` para recuperar el más antiguo. Estos borradores se conservan en memoria hasta cerrar AGCIA. Antes de reintentar un envío múltiple, revisa la cola de cada destino.
- **Cola por sesión**: cada fila del Panel tiene el botón **Cola** (muestra el recuento y el estado: `Cola (3)`, `Cola (2 · pausa)`, `Cola (2 · envío)` o `Cola (3 · deshab.)`). Al abrirlo puedes añadir prompts, editarlos, reordenarlos con `↑`/`↓`, borrarlos, vaciar la cola y **pausar o reanudar**.
- **Envío automático**. AGCIA guarda el texto en `queues.json` antes de enviarlo. Para pasar al siguiente prompt espera una señal de un turno nuevo y que la sesión quede disponible. Si faltan los hooks o el receptor está en otra ventana, se deshabilita el envío automático.
- **Codex**. Si el agente solo informa del final del turno, AGCIA comprueba el proceso, la conversación, el identificador del turno y la coincidencia con el prompt. Una notificación repetida no hace avanzar la cola. Si el helper no puede identificar el proceso, revisa la conversación en la terminal. Para disponer de esta comprobación necesitas el helper actualizado.
- **Sin confirmar**. Si se interrumpe el envío, comprueba en la terminal si el agente recibió el prompt. Si sigue esperando un evento, pulsa **Pausar**. En **Cola**, usa **Marcar recibido** si ya lo tiene o **Dejar pendiente** para volver a intentarlo. La cola sigue en pausa hasta que elijas **Reanudar**.
- **Al reiniciar y al cerrar**. Las colas guardadas arrancan en pausa. Si cierras una pestaña o un panel con prompts pendientes, AGCIA te permite conservar la cola o descartarla. Para usar **Enviar a…** y las colas, abre AGCIA en modo normal. Los inicios temporales con `--cmd`, `--cwd`, `--session` o `--socket` carecen de almacenamiento persistente para recuperar los envíos.
- **Recuperar una cola sin sesión**. Abre **Enviar a…** con `Ctrl+Shift+Q` y elige **Colas sin sesión** con `Ctrl+O`. Usa las flechas y pulsa `Intro` para revisar los mensajes. Selecciona una conversación activa con la cola vacía y comprueba el destino antes de pulsar **Confirmar reasignación**. La cola queda en pausa. Con `Esc` puedes cancelar la reasignación.

AGCIA puede leer colas anteriores. Al guardar cambios usa la versión 2 de `queues.json`, que distingue los envíos sin confirmar. Si vuelves a una versión de AGCIA que solo entiende el formato anterior, necesitarás abrir la versión nueva para gestionar esas colas.

## Uso de IA y trabajo

Abre **Archivo → Uso de IA y trabajo** o pulsa `Ctrl+Shift+U`. Para cambiar de pestaña, haz clic o usa `←` y `→`. Si hay un filtro de agente, `Esc` lo quita. Vuelve a pulsar `Esc` para salir.

AGCIA procesa los registros **en tu equipo**, incluidos los de Claude Code en `~/.claude/projects/` de WSL. La caché de uso conserva metadatos y cifras. El texto de las conversaciones queda fuera de esa caché y el cálculo no usa la red. La vista también muestra los demás agentes detectados, como Codex, OpenCode y Gemini.

Al pasar el puntero por las pestañas, los periodos, las tarjetas o los gráficos se resalta el elemento que estás leyendo. Si desactivas las animaciones en Windows, el resaltado cambia de inmediato.

### Pestaña «Uso de IA»

- **Selector de periodo**: 7 días, 30 días, 90 días o Todo.
- **Cuatro tarjetas**: *tokens de entrada* (con el porcentaje que viene de la caché), *tokens de salida por turno*, *tareas y turnos* y *tiempo de agente* (con la concurrencia máxima). Cada una muestra el cambio porcentual frente al periodo anterior de igual duración y unas mini-barras por día. Con «Todo» no hay comparación.
- **Tokens por día**: la entrada hacia arriba y la salida hacia abajo.
- **Cuándo trabajas**: mapa de calor de día de la semana por hora.
- **Modelos** (con barra de proporción por proveedor) y **Agentes**: un clic en un agente filtra todo; otro clic, o `Esc`, quita el filtro.

Cómo se calculan las cifras:

- **Tokens de entrada** = entrada directa + creación de caché + lectura de caché. El «% desde caché» es la lectura de caché dividida por la entrada total.
- **Turno** = una respuesta del asistente con consumo registrado. **Tarea** = una sesión (el archivo principal de conversación). Los subagentes cuentan. El modelo interno `<synthetic>` se ignora.
- **Tiempo de agente**: suma de los intervalos entre mensajes consecutivos de una sesión, con un tope de 5 minutos por hueco (un hueco mayor se considera inactividad). La **concurrencia máxima** es el mayor número de sesiones o subagentes con actividad solapada.
- El proveedor de cada modelo se deduce por su nombre (claude → Anthropic, gemini → Google, gpt/o → OpenAI); los desconocidos van a «Otros».
- No se calcula coste en dinero: las cifras son tokens y tiempo.
- La primera vez AGCIA indexa todos los registros (con progreso visible, sin bloquear la ventana); después guarda una caché y solo lee lo añadido. Con la vista cerrada no consume nada.
- Cuando un registro de Codex incorpora la carpeta del proyecto después de la primera lectura, la siguiente actualización corrige la atribución del uso ya registrado. No hace falta borrar la caché.

### Pestaña «Trabajo»

Una tarjeta por cada proyecto abierto en AGCIA con: cuántas sesiones de Claude tiene y las últimas cinco (fecha y duración, sin texto), el **tiempo activo** (misma regla que arriba), la rama de git y los **commits del día** (recuento y asuntos), y el **estado de las stories** si el proyecto tiene un `PROJECT-STATE.md` (solo cuántas hay en cada estado). Los proyectos de Windows sin registros en WSL aparecen sin sesiones. Es de solo lectura: no edita nada.

## Decoración de git

En un proyecto con repositorio git, el árbol colorea el **nombre** de cada archivo según su estado, como en VS Code, y añade una letra a la derecha:

| Letra | Estado | Color |
|---|---|---|
| U / A | nuevo o sin seguimiento | verde |
| M | modificado | ámbar |
| D | eliminado | rojo |
| R | renombrado | azul |
| C | conflicto | rojo de aviso |
| (atenuado) | ignorado | gris |

Las carpetas que contienen cambios heredan el color del estado más importante de su contenido (conflicto, eliminado, modificado, renombrado, nuevo, en ese orden), con un punto en lugar de letra. Las carpetas ignoradas se atenúan. La cabecera del visor muestra el mismo color y letra del archivo abierto, y se actualiza al guardar o al cambiar de estado (por ejemplo, con `git checkout`) sin recargar. El icono conserva su color por tipo: el color de git afecta solo al nombre y a la letra. Sin repositorio no hay colores ni letras. No hay sondeo: la decoración se refresca por los avisos de cambios de archivos y de `.git`.

## Configuración

Todo lo que puedes ajustar en AGCIA está en un solo sitio: la vista **Ajustes**. Esta sección explica cada función y cómo se guarda en `config.toml`, el archivo de configuración (vive en la carpeta de datos de AGCIA, `%APPDATA%\agm`, junto a `state.json`).

### Ajustes

Se abre desde el menú «Archivo» → **Ajustes** o desde la paleta (`Ctrl+Shift+P`). Es una vista propia, con su pestaña (como el manual): `Esc` o la `×` vuelven a donde estabas. Es un formulario sobre `config.toml`: cada cambio se guarda al momento (sin botón «Guardar») y conserva los comentarios y las claves que hayas puesto a mano en el archivo.

Los campos están en grupos: **Apariencia** (tema), **Terminales** (comando de las pestañas nuevas, carpeta inicial y confirmar pegado multilínea), **Editor** (ajuste de línea en código), **Árbol de archivos** (patrones ocultos globales y del proyecto), **Notificaciones** (No molestar), **Arranque y WSL** (socket y sesión de tmux, distribución), **Atajos de teclado**, **Plantillas de prompt**, **Tareas del proyecto** y **Plantillas de layout**.

Se maneja solo con teclado: `↑`/`↓` (o `Tab`/`Mayús+Tab`) cambian de campo, `←`/`→` eligen el tema o fijan un interruptor, `Enter` o `Espacio` activan, y en un campo de texto basta teclear (o `F2`) para editarlo; `Enter` confirma y `Esc` cancela la edición. Un valor inválido (por ejemplo, un socket con espacios) se rechaza con su motivo y **no toca el archivo**.

**Se aplica al instante:** el tema (toda la ventana, terminales y editor, sin perder sesiones), el comando de las pestañas nuevas, el ajuste de línea en código, «No molestar», el filtro del árbol y los atajos.

**Rige al reiniciar** (el campo lleva la etiqueta «Al reiniciar»): la carpeta inicial, el socket y la sesión de tmux y la distribución de WSL. Se guardan al instante, pero se usan al abrir la próxima ventana de AGCIA.

### Temas

En **Ajustes › Apariencia** puedes elegir entre nueve temas. También puedes abrir la paleta con `Ctrl+Shift+P` y escribir el nombre del tema. El cambio se aplica de inmediato a la ventana, las terminales, el editor, el árbol y este manual. AGCIA recuerda tu elección al reiniciar y conserva las sesiones abiertas.

- **Oscuro** es el predeterminado. **Claro** usa tonos neutros y **VS Code** destaca la barra de estado en azul.
- **Arcilla** combina fondos de arena tostada con texto oscuro.
- **Tierra** combina superficies marrón oscuro, texto marfil y acentos de cobre. La terminal tiene un fondo casi negro. Escribe «Tema: Tierra» en la paleta para activarlo.

Cuatro temas se inspiran en portadas de álbumes.

- **Man's Best Friend** de Sabrina Carpenter combina fondos marfil, sombras malva y una barra de estado marrón oscuro con detalles cobre y carmín.
- **DATA** de Tainy destaca el rosa pastel y los acentos neón sobre grafito.
- **Canciones de Teselia** de Suei usa azul tinta con ocre, oliva y rosa.
- **MUSU** de RMAND combina negro, azul profundo y cobalto.

### Editar `config.toml` a mano

Puedes editar `config.toml` con cualquier editor; Ajustes conserva tus comentarios y las claves que no conoce. Las claves son:

| Clave | Qué es |
|---|---|
| `theme` | Tema: `dark` (o `oscuro`), `light` (o `claro`), `vscode` (`vs code` o `vs-code`), `clay` (`arcilla` o `beige`), `earth` (`tierra`), `mans-best-friend`, `data`, `teselia` y `musu`. Da igual mayúsculas o minúsculas. |
| `cmd` | Comando de las pestañas nuevas (por defecto, `claude`). |
| `cwd` | Carpeta de la primera pestaña cuando no hay estado guardado. |
| `paste_confirm` | `true` (por defecto): pide confirmación al pegar texto de 2 o más líneas en una terminal. |
| `socket`, `session`, `distro` | Socket y sesión de tmux, y distribución de WSL (por defecto `agm`, automática y `Ubuntu`). |
| `wrap_default_code` | `true`: los archivos de código parten con ajuste de línea. |
| `font_px` | Tamaño de la fuente, de 8 a 32 (lo escribe el zoom). |
| `dnd` | `true`: «No molestar» activo. |
| `hide_ignored` | Opción antigua sin efecto. Puedes quitarla del archivo. |
| `hidden_patterns` | Lista de nombres o globs que el árbol oculta en todos los proyectos. |
| `[projects."<ruta>"]` | Con `hidden_patterns = [...]`: patrones ocultos solo de ese proyecto. |
| `[keys]` | Atajos reasignados: `id_del_comando = "Ctrl+Shift+Y"`. |

Si algún valor es inválido (un tema que no existe, `font_px` fuera de rango, un glob mal escrito, un atajo que no se entiende), AGCIA arranca igualmente con lo válido, usa el valor por defecto para lo inválido (un tema desconocido pasa a Oscuro) y la vista de Ajustes lo muestra en un cuadro de avisos con el campo y el motivo; también se anota en el log. Con la sintaxis rota no se escribe en el archivo (lo estás editando tú): corrígelo y vuelve a abrir Ajustes.

### Zoom de la fuente

`Ctrl++` (o `Ctrl+=`) agranda y `Ctrl+-` reduce el tamaño de letra de **terminales, editor, visor y este manual**; `Ctrl+0` vuelve a 13 px. El tamaño va de 8 a 32 px, de 1 en 1, y se recuerda al reiniciar (`font_px`). Funciona desde cualquier foco y la tecla no llega al programa de la terminal. Las terminales recalculan sus columnas y filas, y el editor su ajuste de línea. El zoom de las imágenes es independiente (ver «Imágenes»); también están como comandos en la paleta.

### Atajos reasignables

En Ajustes › **Atajos de teclado** cada comando muestra su atajo y dónde actúa. Elige uno y pulsa `Enter` para grabar: teclea la combinación nueva (`Esc` cancela). `Supr` restablece el atajo elegido y «Restablecer todos» vuelve a los de fábrica. AGCIA rechaza con un mensaje los atajos ya usados en el mismo ámbito, las combinaciones `Ctrl+Alt+letra` (con AltGr escriben caracteres) y los protegidos (marcados «Protegido»). Los cambios actúan al instante, se guardan en `[keys]` de `config.toml`, y la paleta y los menús muestran siempre el atajo vigente; las tablas de la «Guía de atajos» siguen mostrando los de fábrica.

### Pestañas y terminales con nombre y color

- **Pestañas de proyecto**: `F2` (con el foco fuera de la terminal y del árbol), **doble clic** o clic derecho › **Renombrar** editan el nombre en su sitio (`Enter` confirma, `Esc` cancela). El menú del clic derecho también ofrece **Restablecer nombre** y ocho **colores**: la pestaña lleva un filete de ese color (cumple el contraste en todos los temas).
- **Terminales**: doble clic en su fila de la lista de terminales (o el comando «Renombrar el terminal enfocado» de la paleta). Un terminal se muestra como «bash 1»: escribe un nombre («build»), un número («bash 3», o solo «7») o ambos («build 2»). Volver al texto por defecto lo restablece.
- Son solo etiquetas: no cambian la sesión de tmux. Se guardan en `state.json` y vuelven al reiniciar.

### Árbol: ignorados y patrones ocultos

- **Archivos ignorados por Git**. Las reglas de `.gitignore` y `.git/info/exclude` ya no ocultan entradas. AGCIA las muestra atenuadas. Por ejemplo, puedes abrir una foto en `salidas/` sin cambiar las reglas del repositorio. La búsqueda de contenido conserva sus exclusiones.
- **Patrones ocultos**: nombres o globs separados por comas (`node_modules, *.log`) que el árbol no muestra en ningún proyecto. En **Patrones de este proyecto** (o «Patrones del proyecto…» en el menú del espacio vacío del árbol) defines los que valen solo para el proyecto activo, además de los globales; se guardan en `[projects."<ruta>"]` y la ruta puede escribirse de Windows o de WSL: es el mismo proyecto. Un patrón inválido se rechaza con su motivo.
- **Filtro por nombre**: con el foco en el árbol, escribe para filtrar; la cabecera dice «M de N entradas» mientras hay texto. Lo que el filtro o los patrones dejan fuera no se opera: al eliminar una carpeta el aviso lo indica («incluye elementos ocultos por el filtro»).
- Más datos del árbol (orden natural, deselección, recargar con `F5`) están en «Árbol de archivos».

### No molestar

Silencia las notificaciones de Windows de AGCIA; el estado de las sesiones sigue visible en el Panel y en las pestañas. Se activa en Ajustes › Notificaciones, con la paleta («Activar No molestar» / «Desactivar No molestar») o con un clic en el indicador de la barra de estado (campana «Avisos»; campana tachada «No molestar»). Se recuerda al reiniciar (`dnd`).

### Ayuda: manual, helper y diagnóstico

El menú **Ayuda** (`F1` o `Alt+H`, ver el principio) y la paleta reúnen:

- **Manual de usuario**: este texto, con índice lateral, búsqueda y el zoom de la fuente.
- **Actualizar helper de WSL** (o «Instalar»): el ayudante de WSL viene dentro de AGCIA. Si falta o es antiguo, una **banda** lo avisa con el botón «Instalar» o «Actualizar»: un clic lo deja en `~/.local/bin/agm-helper` sin abrir una terminal ni usar `scripts/install-helper.sh`, y AGCIA se reconecta sola al nuevo (las sesiones siguen vivas). Si la instalación falla, el helper anterior queda intacto y el mensaje dice qué hacer. «Cerrar» oculta la banda.
- **Instalar hooks (Claude, Antigravity, Codex, Gemini y OpenCode)**: instala los hooks que alimentan el Panel y la cola de prompts (deja una copia `.agm-bak` de cada archivo modificado).
- **Diagnóstico: estado de los agentes** muestra las versiones y huellas de compilación de AGCIA, del helper incluido y del conectado, cuando están disponibles. Para cada agente puedes consultar sus funciones, si se detectó la configuración de hooks y cuándo llegó el último evento a la ventana. Pulsa `F5` para comprobar de nuevo, `Ctrl+C` para copiar el informe o `Esc` para salir.
- Si el diagnóstico indica que al helper le falta una función, usa **Ayuda → Actualizar helper de WSL**. Dos compilaciones con el mismo número de versión pueden ofrecer funciones diferentes. Si solo falta la configuración de un agente, revisa sus hooks y vuelve a comprobar el estado.
- **Copiar información** permite compartir el diagnóstico con las versiones de tmux, la distribución, Windows y el tema. El informe omite rutas, identificadores de conversaciones y mensajes. También puedes abrir la carpeta del log o consultar `%LOCALAPPDATA%\agm\logs\agm.log` en el editor si tienes un proyecto abierto.

### Plantillas de prompt (`Ctrl+Shift+I`)

Permiten guardar prompts frecuentes (globales o propios de un proyecto) en `library.json` (hasta 500 plantillas, máx. 8 KiB por plantilla) e insertarlos en la terminal activa **sin pulsar Intro**.

- **Gestionar**: en **Ajustes → Plantillas de prompt** puedes crear, editar y borrar plantillas, eligiendo si son globales o del proyecto activo (sin nombres repetidos en el mismo ámbito).
- **Variables**: puedes usar `{archivo}` (el archivo abierto en el editor), `{seleccion}` (el texto seleccionado en el editor o, si no hay, en la terminal) y `{proyecto}` (el nombre del proyecto). Escribe `{{` y `}}` para llaves literales. Si falta el valor de alguna variable al insertar, un diálogo te lo pide antes de pegar.
- **Insertar**: pulsa **`Ctrl+Shift+I`** desde cualquier foco (abre la paleta filtrada por `plantilla: `) o elige una plantilla en la paleta (`Ctrl+Shift+P`). El texto se sanea y se pega sin Intro (si tiene 2 o más líneas, pide confirmación antes de pegarlo).

### Tareas por proyecto

Cada proyecto puede definir sus propias tareas en **`.agcia/tasks.toml`** (`[[task]]` con `name`, `command`, opcionales `dir` relativo a la raíz y `key` como atajo global).

- **Gestionar y sugerencias**: en **Ajustes → Tareas del proyecto** puedes crear, editar, borrar y asignar atajos a las tareas (se guardan en `.agcia/tasks.toml`). Si el proyecto tiene `package.json`, `Makefile` o `Cargo.toml`, AGCIA muestra **tareas sugeridas** para añadirlas con un clic; las sugerencias nunca se ejecutan solas.
- **Ejecutar**: abre la paleta (`Ctrl+Shift+P`) y elige `tarea: <nombre>`, o pulsa su atajo asignado (validado con las mismas reglas que los atajos globales: sin `Ctrl+Alt+<letra>`). Puedes elegir un panel nuevo o reutilizar una terminal Bash. AGCIA comprueba que el shell esté en primer plano y en el directorio previsto, que puede ser la raíz o la subcarpeta `dir`. Si el panel cambió, hay otro programa activo o la carpeta es distinta, elige un panel nuevo. El comando se escribe tal cual, sin interpolar el nombre de la tarea.
- **Confianza por SHA-256**: la primera vez que ejecutas una tarea de un proyecto —o cada vez que cambia `.agcia/tasks.toml` en disco— AGCIA pide confirmación mostrando el comando exacto antes de ejecutarlo (`tasks-trust.json`). Si `.agcia/tasks.toml` tiene errores de sintaxis o alguna entrada inválida, AGCIA avisa sin romper el proyecto.

### Plantillas de layout

Guardan la estructura de divisiones de paneles, sus proporciones y comandos iniciales opcionales (solo en paneles shell/`bash`) en `library.json` (hasta 200 plantillas, globales o por proyecto).

- **Guardar**: abre la paleta (`Ctrl+Shift+P`) y ejecuta **Guardar layout como plantilla**, indica un nombre, si es global o del proyecto y, si quieres, qué comando inicial debe lanzarse en cada panel `bash`.
- **Editar y aplicar**: desde **Ajustes → Plantillas de layout** o desde la paleta (**Aplicar plantilla de layout: `<nombre>`**) puedes aplicarla en **otra pestaña de la misma carpeta** o **reemplazar la pestaña actual** (si hay sesiones vivas pide confirmación antes de cerrarlas). Cada panel se crea con sesiones tmux frescas y los paneles de agente arrancan limpios.

## Persistencia y reenganche

AGCIA recuerda tu espacio de trabajo y lo restaura al abrir: pestañas, terminales, divisiones y maximizado, el ancho del árbol, la proporción visor/terminal de cada pestaña, el archivo abierto, y el periodo y la pestaña de la vista de uso. Los datos viven en la carpeta de datos de AGCIA (`%APPDATA%\agm`): `state.json` guarda el espacio de trabajo (incluidos los nombres y colores de pestañas y terminales), `folders.json` las favoritas y recientes, `config.toml` tu configuración (ver «Configuración»), `library.json` tus plantillas de prompt y de layout, `queues.json` las colas de prompts (siempre en pausa al reiniciar) y `tasks-trust.json` las tareas confiadas de `.agcia/tasks.toml`.

Las terminales de AGCIA usan un servidor de tmux propio en WSL. **Sobreviven al cierre de la ventana** y, al volver a abrirla, AGCIA se conecta al mismo proceso. Las sesiones de otros servidores de tmux permanecen intactas.

Si tmux deja de estar disponible, por ejemplo tras reiniciar Windows, AGCIA intenta recuperar cada conversación por su identificador. Si falta el identificador, como puede ocurrir con paneles guardados en una versión anterior, o si el proveedor rechaza la reanudación, el panel avisa y te permite elegir otra conversación con `Ctrl+Shift+A`. AGCIA evita abrir automáticamente la última conversación de la carpeta.

AGCIA guarda el identificador al elegir una conversación en el historial o al verificar que un evento pertenece al proceso del panel. Si el proveedor envía eventos sin información suficiente para identificar ese proceso, abre la conversación desde el historial para que quede registrada. En una terminal de agente que terminó, **Continuar conversación** vuelve a solicitar el identificador guardado, **Historial** permite elegir otra y **Nueva conversación** inicia una sesión desde cero. La opción de continuar solo aparece cuando hay un identificador.

AGCIA no abre ninguna ventana de consola (de `wsl.exe` o de PowerShell) al arrancar ni mientras funciona.

## Solución de problemas

- **No puedo escribir en una terminal**: pulsa `Ctrl+Shift+R` (Recuperar terminal). Sale del modo copia de tmux, libera el teclado y reengancha el cliente si hace falta, sin perder nada. Ver «Recuperar un terminal».
- **«Helper antiguo» o «Falta el helper en WSL»** (en el Panel, el árbol o la vista de uso): el ayudante de WSL no está instalado o es de otra versión. Lo más fácil: **Ayuda → Actualizar helper de WSL** (o «Instalar») o el botón de la banda; ver [Ayuda: manual, helper y diagnóstico](#ayuda-manual-helper-y-diagnóstico). Si prefieres el script, abre una terminal de WSL (puede ser una de AGCIA), entra en la carpeta del código fuente de AGCIA (el repositorio desde el que se compiló la aplicación; el script no existe fuera de él) y ejecuta `bash scripts/install-helper.sh`. Compila el ayudante con `cargo`, así que necesita Rust instalado en WSL, y lo deja en `~/.local/bin/agm-helper`. Después pulsa «Volver a comprobar» (o «Actualizar»).
- **«Faltan los hooks de AGCIA»** (o **la cola de prompts aparece deshabilitada**): ejecuta en WSL `~/.local/bin/agm-helper install-hooks --all` y pulsa «Volver a comprobar». También está en **Ayuda → Instalar hooks (Claude, Antigravity, Codex, Gemini y OpenCode)**. Sin hooks activos (o si otra ventana de AGCIA tiene el receptor) el Panel no conoce el estado de las sesiones y la cola queda deshabilitada.
- **`Ctrl+V` no pega dentro de `vim`, `nano` o `less`**: en aplicaciones de pantalla alterna `Ctrl+V` envía `^V` a la aplicación (por ejemplo, para entrar en bloque visual en `vim`). Usa `Ctrl+Shift+V` o `Shift+Insert` para pegar el portapapeles igualmente.
- **Una tarea de `.agcia/tasks.toml` vuelve a pedir confirmación o avisa de error**: cualquier cambio en `.agcia/tasks.toml` invalida la confianza previa (hash SHA-256) y vuelve a mostrar el comando exacto para confirmar; si el archivo supera 64 KiB o tiene sintaxis inválida, Ajustes › Tareas del proyecto muestra el detalle del fallo.
- **El historial de sesiones o `Ctrl+Shift+F` en la terminal piden actualizar el helper**: abre **Ayuda → Actualizar helper de WSL** para instalar el ayudante embebido con soporte de `transcripts` y `capture`.
- **`Alt+Z` no ajusta las líneas**: el overlay de NVIDIA (GeForce Experience) suele capturar `Alt+Z` en todo el sistema. Usa `Alt+Shift+Z` (el atajo de la guía), el comando «Ajuste de línea» de la paleta, o desactiva ese atajo en el overlay de NVIDIA. Recuerda que hace falta el foco en el editor, no en el árbol.
- **`Ctrl+Alt+←` / `Ctrl+Alt+→` no mueven nada en bash**: en una terminal con el foco, esas teclas se envían al shell, y bash no las asocia a ninguna acción. Para mover el divisor, pon el foco fuera del terminal (en el árbol o el visor). Si quieres que bash las use para saltar por palabras, añade a `~/.inputrc`:

  ```
  "\e[1;7D": backward-word
  "\e[1;7C": forward-word
  ```

  y abre una terminal nueva (o ejecuta `bind -f ~/.inputrc`).
- **`Ctrl+P` o `Alt+F` no abren lo que esperaba en el terminal**: en un terminal esas teclas son de readline (historial anterior, avanzar palabra). Usa `Ctrl+Shift+P` (paleta de comandos, con «Buscar archivo por nombre») y `Ctrl+Shift+O`, que funcionan desde cualquier foco.
- **`Ctrl+Alt+U` ya no abre la vista de uso (y escribe «ú»)**: desde la v1.7 el atajo es `Ctrl+Shift+U`. Con algunos teclados (por ejemplo, US-Internacional) `Ctrl+Alt` es AltGr y cualquier `Ctrl+Alt+letra` produce un carácter; AGCIA nunca interpreta esas combinaciones como atajos.
- **`F1` no abre la Ayuda con el foco en una terminal**: desde la v1.7 `F1` llega al programa de la terminal (ayuda de vim, htop, mc…). Con el foco en el árbol o el visor abre el menú Ayuda; desde la terminal usa el menú con el ratón o la paleta.
- **No se pegó la imagen del portapapeles**: el portapapeles debe contener una imagen (recorte de pantalla, no un archivo). En el árbol, `Ctrl+V` crea el PNG; en una terminal, inserta su ruta; en el editor, no pega imágenes. Si no hay nada pegable, AGCIA lo avisa discretamente.
- **Si falta un archivo**, pulsa `Esc` para cerrar el filtro por nombre, revisa los patrones ocultos y pulsa `F5` en el árbol. Por encima de 8000 carpetas, la vigilancia automática se limita a los primeros niveles. En WSL comprueba que el ayudante esté actualizado. Para comprobar el contenido de un archivo abierto, vuelve a enfocar el visor.
- **`Ctrl+clic` no subraya o no abre una ruta**: solo se enlaza lo que existe, y una ruta relativa se busca en la carpeta actual de la terminal y luego en la del proyecto; si el nombre lleva espacios, enciérralo entre comillas. Con el ayudante de WSL anterior a la versión 1.5 la comprobación es más lenta y limitada; reinstálalo como en el punto «Helper antiguo» (`bash scripts/install-helper.sh`) y reinicia AGCIA. Ver «Enlaces de ruta en la terminal».
- **Los hipervínculos OSC 8 de un programa no se abren con `Ctrl+clic`**: hace falta tmux 3.4 o posterior y un servidor tmux iniciado después de actualizar AGCIA (los servidores ya en marcha no los pasan); las rutas y URL visibles funcionan igualmente.
- **Un lote de archivos se detiene al primer error («K de N completados; se detuvo: …»)**: el ayudante de WSL instalado es anterior a la versión 1.4 y no sabe continuar tras un fallo. Reinstálalo como en el punto «Helper antiguo» (`bash scripts/install-helper.sh`) y reinicia AGCIA. Con el ayudante nuevo, el resto del lote se completa y solo se avisa de lo que falló.
- **«Barra de la terminal en modo lento»**, o una imagen de WSL de entre 16 y 50 MB que dice «solo se pudieron leer …»: el ayudante de WSL instalado es anterior a la versión 1.3. Reinstálalo como en el punto «Helper antiguo» (`bash scripts/install-helper.sh`) y reinicia AGCIA. Mientras tanto la barra de la terminal funciona en modo lento y esas imágenes no se muestran.
- **Tras usar la barra de una terminal no puedo escribir**: la terminal se quedó en modo copia (banda visible). Arrastra el pulgar hasta abajo del todo, pulsa `Esc` o usa `Ctrl+Shift+R` (Recuperar terminal): sale del modo copia y entrega lo que hubieras tecleado.
- **El ayudante no responde tras `wsl --shutdown`**: AGCIA reengancha el ayudante y las terminales solas; si algo no vuelve, usa «Recuperar terminal».
- **La vista de uso dice «No se pudo leer el trabajo por proyecto»** o no muestra datos: comprueba que el ayudante de WSL esté instalado y que existan registros en `~/.claude/projects/`.

## Guía de atajos

Cada tabla agrupa los atajos según **dónde actúan**. «Cualquier foco» significa que funcionan estés donde estés; «Fuera del terminal» significa que en una terminal esa tecla sigue siendo de readline (el editor de la línea de comandos de bash) y AGCIA no la intercepta. Las teclas se escriben como se pulsan: `Ctrl+Shift+R` es Ctrl y Mayús y R a la vez. En un teclado sin tecla `Supr` o `RePág`, usa la equivalente de tu teclado.

Estas tablas muestran los atajos **por defecto**. Puedes cambiarlos en **Archivo → Ajustes → Atajos de teclado** (ver [Atajos reasignables](#atajos-reasignables); ahí mismo puedes restablecer uno o todos); la paleta y los menús muestran siempre el atajo vigente.

### Atajos que cambiaron en la v1.7

Para que no haya teclas repetidas ni combinaciones problemáticas, algunos atajos cambiaron. Si tu mano sigue pulsando el de antes, esto es lo que pasa ahora:

- `Ctrl+Shift+F` (mostrar u ocultar el árbol) → **`Ctrl+Shift+B`** desde cualquier foco, o **`Ctrl+B`** con el foco fuera del terminal. `Ctrl+Shift+F` ya no oculta el árbol: desde la versión 1.8 es la búsqueda en todo el proyecto.
- `Ctrl+Shift+B` (dividir en columnas) → **`Ctrl+Shift+H`**; `Ctrl+Shift+N` (dividir en filas) → **`Ctrl+Shift+J`**. `Ctrl+Shift+D` y `Ctrl+Shift+E` no cambian.
- `Ctrl+Alt+U` (Uso de IA y trabajo) → **`Ctrl+Shift+U`** (con AltGr, `Ctrl+Alt` escribe caracteres).
- `Alt+Z` (ajuste de línea) → **`Alt+Shift+Z`** (el overlay de NVIDIA captura `Alt+Z`).
- `F1` (menú Ayuda) ya no se consume con el foco en una terminal; sigue funcionando fuera de ella, igual que `Alt+H`.
- Nuevo: **`Ctrl+1…9`** cambian al proyecto 1…9. Solo se consumen si ese proyecto existe (con el foco en una terminal); si no, la tecla sigue siendo del programa.

### Atajos globales

Funcionan desde cualquier foco, también con una terminal enfocada (no chocan con readline ni con claude).

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `Ctrl+Shift+O` | Cualquier foco | Abrir el menú Archivo | Abre (o cierra) el menú Archivo: abrir carpeta, favoritas y recientes. No choca con ningún programa de la terminal. |
| `Ctrl+Shift+T` | Cualquier foco | Abrir una carpeta como pestaña | Abre el selector de carpetas de Windows y crea una pestaña con la carpeta elegida (o enfoca la que ya esté abierta). |
| `Ctrl+Shift+P` | Cualquier foco | Abrir la paleta de comandos | Abre la paleta con todos los comandos y su atajo (los que no valen ahora salen atenuados); escribe para filtrar, también con letras salteadas. Incluye «Tema: Oscuro/Claro/VS Code/Arcilla/Tierra» y «Buscar archivo por nombre», que cambia a la búsqueda de archivos. |
| `Ctrl+Shift+B` | Cualquier foco | Mostrar u ocultar el árbol (también dentro del terminal) | Oculta o muestra el árbol de archivos del proyecto para ganar espacio; funciona también con una terminal enfocada. `Ctrl+Shift+F` ya no hace esto: desde la versión 1.8 es la búsqueda en todo el proyecto. |
| `Ctrl+1…9` | Cualquier foco | Ir al proyecto (pestaña) N; con menos proyectos no hace nada | `Ctrl+1` activa la primera pestaña de proyecto, `Ctrl+2` la segunda, etc. (no cuenta «Panel»). Si no existe esa pestaña no cambia nada: con el foco en una terminal la tecla le llega al programa (`Ctrl+2…8` son teclas de control de readline y vim), y fuera de la terminal se ignora. Con el proyecto N abierto, `Ctrl+N` se queda para AGCIA. |
| `Ctrl++` | Cualquier foco | Ampliar la fuente del terminal y del editor (también Ctrl+=) | Sube un píxel el tamaño de letra del terminal y del visor/editor (de 8 a 32 px). `Ctrl+=` hace lo mismo para los teclados donde `+` necesita Mayús. El cambio se guarda en `config.toml` (`font_px`) y se conserva al reiniciar. Estas teclas no llegan al programa del terminal. |
| `Ctrl+-` | Cualquier foco | Reducir la fuente del terminal y del editor | Baja un píxel el tamaño de letra (mínimo 8 px). La rejilla del terminal se recalcula y el programa recibe el nuevo tamaño (`stty size` coincide con lo que ves). |
| `Ctrl+0` | Cualquier foco | Restablecer la fuente a 13 px | Vuelve al tamaño por defecto de terminal y editor. |
| `Ctrl+Shift+W` | Cualquier foco | Cerrar la pestaña y sus terminales | Cierra la pestaña activa y termina sus sesiones de tmux; pide confirmación si hay un programa corriendo. |
| `Ctrl+Shift+K` | Cualquier foco | Cerrar la pestaña sin terminar sus terminales | Cierra la pestaña pero deja vivas sus terminales en tmux; al reabrir la carpeta se reenganchan con sus divisiones. |
| `Ctrl+AvPág` | Cualquier foco | Pestaña siguiente | Activa la pestaña de la derecha; la rueda empieza en «Panel» y da la vuelta al llegar al final. |
| `Ctrl+RePág` | Cualquier foco | Pestaña anterior | Activa la pestaña de la izquierda; la rueda empieza en «Panel» y da la vuelta. |
| `Ctrl+Tab` | Cualquier foco | Pestaña siguiente (alternativa) | Igual que Ctrl+AvPág: pasa a la pestaña siguiente. |
| `Ctrl+Shift+Tab` | Cualquier foco | Pestaña anterior (alternativa) | Igual que Ctrl+RePág: vuelve a la pestaña anterior. |
| `Ctrl+Shift+←/→` | Cualquier foco | Mover la pestaña a la izquierda o a la derecha | Cambia de sitio la pestaña activa: con la flecha izquierda la adelanta y con la derecha la retrasa (da la vuelta en los extremos). |
| `Ctrl+Shift+U` | Cualquier foco | Abrir o cerrar Uso de IA y trabajo | Abre la vista de uso de IA y trabajo; si ya está abierta, la cierra. Sustituye a Ctrl+Alt+U, que con AltGr es texto. |
| `Ctrl+Shift+A` | Cualquier foco | Abrir el historial de sesiones | Abre el historial de sesiones de agentes del proyecto para filtrar por texto/fecha y reanudar una sesión en un panel nuevo. |
| `Ctrl+Shift+I` | Cualquier foco | Abrir las plantillas de prompt | Abre la paleta filtrada en tus plantillas de prompt (`plantilla: …`) para insertar una en la terminal activa sin Intro. |
| `Ctrl+Shift+Q` | Cualquier foco | Enviar un prompt a varias sesiones | Abre el diálogo para enviar un mismo prompt a varias sesiones (inmediato o en cola tras confirmar el recuento). |
| `Alt+Espacio` | Cualquier foco | Abrir el menú del sistema de la ventana | Abre el menú del sistema de la ventana (mover, tamaño, minimizar, cerrar), como en cualquier ventana de Windows. |
| `Shift+clic en la barra` | Cualquier foco | Saltar al punto pulsado de la barra de desplazamiento | Un clic normal en el canal de una barra avanza una página; con Shift salta directamente a ese punto y puedes seguir arrastrando. |

### Solo fuera del terminal

Estas teclas son de readline cuando el foco está en una terminal, así que AGCIA solo las usa con el foco en el árbol o en el visor/editor. Para lo mismo desde una terminal, usa el atajo global equivalente.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `Alt+F` | Fuera del terminal | Abrir el menú Archivo | Igual que Ctrl+Shift+O, pero solo con el foco en el árbol o en el visor; en el terminal Alt+F es de readline (avanzar una palabra). |
| `Alt+H` | Fuera del terminal | Abrir el menú Ayuda | Abre el menú Ayuda solo con el foco fuera del terminal; en el terminal Alt+H sigue siendo de readline. |
| `F1` | Fuera del terminal | Abrir el menú Ayuda | Abre (o cierra) el menú Ayuda, que da acceso a este manual, solo con el foco en el árbol o el visor; con el foco en una terminal F1 llega al programa (ayuda de vim, htop…). |
| `F2` | Fuera del terminal y del árbol | Renombrar la pestaña del proyecto | Edita el nombre de la pestaña activa en su propio sitio (`Enter` confirma, `Esc` cancela). Con el foco en el árbol `F2` renombra el archivo y en el terminal llega al programa. También: doble clic en la pestaña o clic derecho → Renombrar. |
| `Ctrl+B` | Fuera del terminal | Mostrar u ocultar el árbol | Oculta o muestra el árbol solo con el foco fuera del terminal; en el terminal Ctrl+B es de readline (retroceder un carácter). Desde una terminal usa Ctrl+Shift+B. |
| `Ctrl+P` | Fuera del terminal | Buscar archivo por nombre | Abre la paleta de búsqueda solo con el foco en el árbol o el visor; en el terminal Ctrl+P es el historial de readline y de claude. |
| `Ctrl+Alt+←/→` | Fuera del terminal | Mover el divisor del árbol o del visor | Mueve con el teclado el divisor entre árbol y zona principal, o entre visor y terminal, a pasos pequeños. |
| `Ctrl+Alt+Shift+←/→` | Fuera del terminal | Mover el divisor a pasos grandes | Igual que Ctrl+Alt+←/→ pero a pasos grandes, para llegar rápido al ancho deseado. |
| `Ctrl+Shift+F` | Fuera del terminal | Buscar en todo el proyecto | Abre la vista de búsqueda en el proyecto (fuera del terminal); con el foco en el terminal la misma tecla busca en el historial de esa terminal. |

### Terminales y paneles

Gestionan las terminales del proyecto activo y funcionan desde cualquier foco. Las de maximizar y navegar solo actúan con dos o más terminales (con una sola siguen a la terminal).

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `Ctrl+Shift+L` | Varios terminales | Abrir Claude aquí | Abre un panel nuevo con claude ejecutándose en la carpeta del proyecto; nunca escribe claude en un shell que estés usando. |
| `Ctrl+Shift+D` | Varios terminales | Dividir en columnas con un shell nuevo | Divide el área de terminales en columnas y abre un shell nuevo en la carpeta del proyecto. |
| `Ctrl+Shift+H` | Varios terminales | Dividir en columnas (alternativa) | Igual que Ctrl+Shift+D: nuevo shell en una columna al lado. Antes era Ctrl+Shift+B, que ahora muestra u oculta el árbol. |
| `Ctrl+Shift+E` | Varios terminales | Dividir en filas con un shell nuevo | Divide el área de terminales en filas y abre un shell nuevo debajo, en la carpeta del proyecto. |
| `Ctrl+Shift+J` | Varios terminales | Dividir en filas (alternativa) | Igual que Ctrl+Shift+E: nuevo shell en una fila debajo. Antes era Ctrl+Shift+N, que ahora queda libre. |
| `Ctrl+Shift+X` | Varios terminales | Cerrar el terminal enfocado | Cierra la terminal con foco y termina su sesión de tmux, con confirmación si hay varias; la única terminal no se cierra con esto. |
| `Ctrl+Shift+M` | Varios terminales | Maximizar o restaurar el terminal | Hace que la terminal activa ocupe toda el área o la devuelve a su división; solo actúa con dos o más terminales. |
| `Ctrl+Shift+AvPág` | Varios terminales | Terminal siguiente | Pasa a la terminal siguiente de la lista (con vuelta); si hay una maximizada, la nueva pasa a ocupar la pantalla. |
| `Ctrl+Shift+RePág` | Varios terminales | Terminal anterior | Pasa a la terminal anterior de la lista (con vuelta); si hay una maximizada, la nueva pasa a ocupar la pantalla. |
| `Alt+Shift+←/↑/→/↓` | Varios terminales | Mover el foco al terminal vecino | Mueve el foco a la terminal vecina en esa dirección. Solo actúa cuando hay varias terminales. |
| `Ctrl+Shift+R` | Varios terminales | Recuperar el terminal bloqueado | Sale del modo copia, libera guardas de teclado obsoletas, devuelve el foco y reengancha el cliente de tmux si murió, sin perder nada. |

### Dentro de una terminal

Actúan con el foco en una terminal. Todo lo demás que escribes va directo al shell o al programa.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `Ctrl+V` | Terminal | Pegar texto, imagen o archivos | Pega también en Codex, Claude, Antigravity y OpenCode. En Vim y Nano conserva la tecla original. |
| `Ctrl+Shift+V` | Terminal | Pegar siempre | Pega siempre (archivos, texto o imagen, también en pantalla alterna y con confirmación multilínea) y avisa si no hay nada pegable; nunca envía Ctrl+V al programa. |
| `Ctrl+Shift+F` | Terminal | Buscar en el historial del terminal | Abre la banda de búsqueda sobre el historial (scrollback) de la terminal enfocada; `Enter`/`↓` y `Mayús+Enter`/`↑` navegan, `Alt+C` alterna Aa y `Esc` sale del modo copia. Fuera del terminal busca en todo el proyecto. |
| `Shift+Insert` | Terminal | Pegar siempre (alternativa) | Alternativa clásica de Ctrl+Shift+V. |
| `Ctrl+Shift+C` | Terminal | Copiar la selección | Copia al portapapeles el texto seleccionado en la terminal (arrastrar también copia y conserva la selección, y con selección activa `Ctrl+C` copia sin enviar `^C`). |
| `Ctrl+Insert` | Terminal | Copiar la selección (alternativa) | Alternativa clásica de Ctrl+Shift+C. |
| `Shift+RePág/AvPág` | Terminal | Recorrer el historial del terminal | Sube o baja una página por el historial que ya salió de la pantalla; en programas de pantalla completa va al programa. |
| `Shift+Inicio/Fin` | Terminal | Ir al principio o al final del historial | Salta al principio o al final del historial de la terminal; en programas de pantalla completa va al programa. |
| `Shift+Enter` | Terminal | Salto de línea sin enviar | Escribe un salto de línea en el prompt de claude sin enviar el mensaje (Alt+Enter hace lo mismo). |
| `Ctrl+clic` | Terminal | Abrir el archivo, la carpeta o el enlace bajo el puntero | Con Ctrl pulsado, las rutas existentes y las URL `http(s)` bajo el puntero se subrayan y el cursor pasa a mano; el clic abre el archivo (en `línea:columna` si la lleva), la imagen, la carpeta en el árbol o la URL en el navegador. El clic no llega al programa de la terminal. Formatos, destinos y límites en «Enlaces de ruta en la terminal». |
| `Esc` | Terminal | Salir del modo copia de tmux | Con la banda «Modo copia» visible, sale del modo copia de tmux y devuelve la escritura normal. |

### Árbol de archivos

Actúan solo con el foco en el árbol; en la terminal y en el editor esas mismas teclas son de ese componente.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `↑/↓` | Árbol | Mover la selección | Sube o baja la fila seleccionada del árbol. |
| `→` | Árbol | Expandir la carpeta | Expande la carpeta seleccionada para ver su contenido. |
| `←` | Árbol | Colapsar la carpeta o ir a la carpeta padre | Colapsa la carpeta seleccionada; si ya está colapsada o es un archivo, sube a la carpeta que la contiene. |
| `Enter` | Árbol | Abrir el archivo o expandir la carpeta | Abre el archivo seleccionado en el editor y pasa el foco a él; en una carpeta, la expande o la colapsa. |
| `Esc` | Árbol | Devolver el foco al terminal o al visor | Quita el aviso del árbol, si lo hay, y devuelve el foco al terminal (o al visor). |
| `Ctrl+A` | Árbol | Seleccionar todo el árbol | Selecciona todas las filas visibles del árbol (no la raíz). Solo con el foco en el árbol: en el terminal y en el editor `Ctrl+A` sigue siendo de ese componente. |
| `Shift+↑/↓` | Árbol | Extender la selección | Extiende la selección desde el punto de partida hasta la fila de arriba o de abajo; `↑`/`↓` sin `Mayús` vuelven a una sola fila. |
| `Ctrl+clic` | Árbol | Añadir o quitar un elemento de la selección | Añade la fila a la selección o la quita si ya estaba; no abre archivos ni expande carpetas, y el doble clic con `Ctrl` se ignora. |
| `Shift+clic` | Árbol | Seleccionar un rango de elementos | Selecciona todas las filas entre el último elemento pulsado y este; con `Ctrl+Mayús+clic` el rango se suma a lo ya seleccionado. |
| `Esc (varios seleccionados)` | Árbol | Quitar la selección múltiple | Con dos o más elementos seleccionados, `Esc` quita el resaltado y deja solo el foco en el árbol; con uno o ninguno devuelve el foco al terminal. |
| `Ctrl+C` | Árbol | Copiar la selección | Copia los archivos o carpetas seleccionados al portapapeles de Windows; se puede pegar en el Explorador, en VS Code o en otro proyecto. |
| `Ctrl+X` | Árbol | Cortar la selección | Corta los elementos seleccionados; al pegarlo se mueve y el origen se borra solo tras copiarse bien. |
| `Ctrl+V` | Árbol | Pegar archivos o una captura | Pega en la carpeta seleccionada los archivos copiados o, si hay una captura en el portapapeles, crea un PNG con fecha y hora. |
| `Ctrl+N` | Árbol | Crear un archivo nuevo | Crea un archivo nuevo en la carpeta seleccionada y te deja escribir su nombre. |
| `F2` | Árbol | Renombrar | Convierte el nombre del elemento seleccionado en un campo editable. |
| `Supr` | Árbol | Eliminar con confirmación | Elimina los elementos seleccionados tras una sola confirmación: va a la papelera en Windows y se borra definitivamente en WSL. |
| `F5` | Árbol | Recargar el árbol | Vuelve a listar el árbol completo desde disco, igual que el botón ↻ de la cabecera; conserva las carpetas expandidas, la selección y el scroll. |
| `Escribir` | Árbol | Filtrar el árbol por nombre | Con el foco en el árbol, escribir letras o números abre el filtro: solo quedan los nombres que contienen el texto (sin distinguir mayúsculas) y las carpetas que los contienen. `Retroceso` borra; las flechas, `Enter`, `F2`, `Supr`, `F5` y `Ctrl+…` siguen igual. |
| `Esc (con el filtro abierto)` | Árbol | Cerrar el filtro del árbol | Quita el filtro y vuelve a mostrar todo el árbol; un segundo `Esc` devuelve el foco como siempre. |

### Visor y editor

Actúan con el foco en el visor o en el editor, no en el árbol.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `Alt+Shift+Z` | Visor y editor | Activar o desactivar el ajuste de línea | Alterna el ajuste de línea del archivo abierto. Sustituye a Alt+Z, que el overlay de NVIDIA (GeForce Experience) suele capturar en todo el sistema. |

### Visor de solo lectura

Con el foco en el visor de un archivo en solo lectura.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `↑/↓/RePág/AvPág` | Visor | Desplazarse por el archivo | Desplaza el contenido del visor de solo lectura línea a línea o por páginas. |
| `Ctrl+Inicio/Fin` | Visor | Ir al principio o al final del archivo | Salta al principio o al final del archivo en el visor de solo lectura. |
| `←/→` | Visor | Desplazar a los lados | Desplaza el texto a los lados en el visor de solo lectura cuando el ajuste de línea está desactivado. |
| `Ctrl+E` | Visor | Pasar a modo edición | Entra en modo edición con el archivo abierto (el visor de solo lectura es el de archivos que no se pueden editar o que se pidió así). |
| `Esc` | Visor | Devolver el foco al terminal | Devuelve el foco al terminal sin cerrar el visor. |

### Editor

Con el foco en el editor, en modo edición.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `Ctrl+Espacio` | Editor | Autocompletar | Pide sugerencias. Elige con las flechas y acepta con `Tab`. |
| `Ctrl+S` | Editor | Guardar | Guarda el archivo y pregunta antes de sobrescribir si cambió en disco desde que lo abriste. |
| `F5` | Editor | Comparar con el disco | Abre las diferencias de solo lectura ante un cambio externo. Pulsa `Esc` para volver. |
| `Ctrl+E` | Editor | Volver a solo lectura | Sale del modo edición y vuelve al visor de solo lectura; si hay cambios sin guardar, pregunta qué hacer. |
| `Ctrl+Z` | Editor | Deshacer | Deshace la última edición o la última recarga automática desde disco. |
| `Ctrl+Y` | Editor | Rehacer | Rehace lo último que deshiciste. |
| `Ctrl+Shift+Z` | Editor | Rehacer (alternativa) | Alternativa de Ctrl+Y para rehacer. |
| `Ctrl+A` | Editor | Seleccionar todo | Selecciona todo el texto del archivo. |
| `Ctrl+C` | Editor | Copiar la selección del editor | Copia al portapapeles el texto seleccionado en el editor. |
| `Ctrl+X` | Editor | Cortar la selección del editor | Corta el texto seleccionado en el editor y lo lleva al portapapeles. |
| `Ctrl+V` | Editor | Pegar texto en el editor | Pega texto en el cursor; con una imagen en el portapapeles no pega nada y te lo avisa. |
| `Ctrl+←/→` | Editor | Mover el cursor por palabras | Mueve el cursor de palabra en palabra (con Shift, también extiende la selección). |
| `Shift+flechas` | Editor | Extender la selección | Mantén Shift con las flechas, Inicio, Fin, RePág o AvPág para seleccionar texto. |
| `Ctrl+Inicio/Fin` | Editor | Ir al principio o al final del documento | Lleva el cursor al principio o al final del documento. |
| `Inicio/Fin` | Editor | Ir al principio o al final de la línea | Lleva el cursor al principio o al final de la línea (con el ajuste de línea, de la fila visual). |
| `Ctrl+Retroceso` | Editor | Borrar la palabra anterior | Borra la palabra que queda a la izquierda del cursor. |
| `Esc` | Editor | Quitar la selección o devolver el foco | Con una selección, la quita; sin ella, devuelve el foco al terminal sin cerrar el editor. |
| `Ctrl+F` | Editor | Buscar en el archivo | Abre la banda de búsqueda del editor (`Esc` la cierra y devuelve el foco). |
| `Ctrl+H` | Editor | Buscar y reemplazar en el archivo | Abre la banda con el campo de reemplazo; «Reemplazar todo» se deshace con un solo `Ctrl+Z`. |
| `Ctrl+G` | Editor | Ir a la línea (línea o línea:columna) | Pide `n` o `n:col` y lleva el cursor allí (acotado a la última línea). |
| `F3` | Editor | Ir a la coincidencia siguiente | Salta a la coincidencia siguiente de la búsqueda. |
| `Shift+F3` | Editor | Ir a la coincidencia anterior | Salta a la coincidencia anterior de la búsqueda. |
| `Ctrl+W` | Editor | Cerrar el archivo activo | Cierra el archivo de la pestaña de archivo activa (pregunta si hay cambios); `Ctrl+Shift+W` sigue cerrando la pestaña de proyecto. |
| `Alt+Shift+T` | Editor | Reabrir el último archivo cerrado | Reabre el último archivo cerrado (hasta 20); `Ctrl+Shift+T` sigue abriendo una carpeta. |
| `Alt+←` | Editor | Volver a la posición anterior | Retrocede en el historial de posiciones. |
| `Alt+→` | Editor | Ir a la posición siguiente | Avanza en el historial de posiciones. |
| `Alt+F5` | Editor | Saltar al siguiente cambio de git | Lleva el cursor al siguiente bloque modificado respecto a git. |
| `Alt+Shift+F5` | Editor | Saltar al cambio de git anterior | Lleva el cursor al bloque modificado anterior respecto a git. |
| `Ctrl+Shift+V` | Editor | Mostrar u ocultar la vista previa de Markdown | En Markdown alterna entre código y lectura a todo el ancho. |
| `Alt+Shift+V` | Editor | Alternar la vista dividida de Markdown | Muestra el código junto a la vista previa o vuelve a la lectura. |
| `Ctrl+/` | Editor | Comentar o descomentar las líneas | Comenta o descomenta la línea o las líneas seleccionadas según el lenguaje del archivo. |
| `Ctrl+Alt+Shift+↑` | Editor | Duplicar la línea hacia arriba | Duplica la línea (o la selección) encima de sí misma. (`Alt+Shift+↑/↓` mueve el foco entre terminales.) |
| `Ctrl+Alt+Shift+↓` | Editor | Duplicar la línea hacia abajo | Duplica la línea (o la selección) debajo de sí misma. |
| `Alt+↑` | Editor | Mover la línea hacia arriba | Intercambia la línea (o la selección) con la de arriba. |
| `Alt+↓` | Editor | Mover la línea hacia abajo | Intercambia la línea (o la selección) con la de abajo. |
| `Ctrl+D` | Editor | Añadir la siguiente coincidencia a la selección | Selecciona la palabra bajo el cursor y, al repetir, añade la siguiente aparición como otro cursor. |
| `Alt+Shift+L` | Editor | Seleccionar todas las coincidencias | Pone un cursor en cada aparición del texto seleccionado (`Ctrl+Shift+L` es «Abrir Claude aquí»). |
| `Ctrl+clic` | Editor | Añadir un cursor | `Ctrl` + clic añade un cursor en el punto pulsado (solo en el editor). |
| `Alt+Shift+clic` | Editor | Selección en columna | `Alt+Shift` + clic o arrastre crea cursores en columna. |
| `Esc (varios cursores)` | Editor | Quedarse con un solo cursor | Con varios cursores, `Esc` deja solo el principal. |

### Visor de imágenes

Con el foco en una imagen abierta en el visor (haz clic en ella). Son teclas sin modificadores: no chocan con nada porque una imagen no admite escritura.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `+` | Visor de imágenes | Ampliar la imagen | Amplía la imagen un 25 % (hasta el 800 %); también vale el `+` del teclado numérico. |
| `-` | Visor de imágenes | Reducir la imagen | Reduce la imagen un 25 % (hasta el 10 %); también vale el `-` del teclado numérico. |
| `0` | Visor de imágenes | Ajustar la imagen a la vista | Vuelve al modo «Ajustar»: la imagen entera en la vista, sin ampliarla por encima del 100 %. |
| `1` | Visor de imágenes | Ver la imagen al 100 % | Muestra la imagen a tamaño real, un píxel de la imagen por píxel de pantalla. |
| `Ctrl+rueda` | Visor de imágenes | Ampliar o reducir alrededor del puntero | Con el ratón sobre la imagen, amplía o reduce dejando quieto el punto que hay bajo el puntero. |
| `Shift+rueda` | Visor de imágenes | Desplazar la imagen a los lados | Con la imagen más ancha que la vista, la rueda con Shift la mueve en horizontal; sin Shift, en vertical. |
| `Esc` | Visor de imágenes | Devolver el foco al terminal | Devuelve el foco al terminal sin cerrar la imagen. |

### Paleta

Con la paleta abierta; recibe todas las teclas hasta que se cierra.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `>` | Paleta | Escribir al inicio para ver los comandos | Con la paleta de archivos (`Ctrl+P`), si el primer carácter de la búsqueda es >, lista comandos (Abrir Claude aquí, Nuevo terminal, Ajuste de línea...). La paleta de comandos (`Ctrl+Shift+P`) ya los muestra sin escribirlo. |
| `↑/↓` | Paleta | Mover la selección de la paleta | Mueve la selección por la lista de resultados; RePág y AvPág saltan de seis en seis. |
| `Enter` | Paleta | Abrir el archivo o ejecutar el comando | Abre el archivo elegido en el editor o ejecuta el comando elegido. |
| `Esc` | Paleta | Cerrar la paleta | Cierra la paleta sin hacer nada (Ctrl+P y Ctrl+Shift+P también la cierran). |

### Menús Archivo y Ayuda

Con un menú desplegable abierto; recibe todas las teclas. Solo puede haber un menú abierto a la vez.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `↑/↓` | Menús | Moverse por las filas del menú | Mueve la selección por las filas de Archivo o de Ayuda. |
| `Enter` | Menús | Activar la fila | Ejecuta la fila seleccionada: abre la carpeta, la acción o el manual. |
| `Espacio` | Menús | Fijar o quitar una carpeta favorita | Con una carpeta seleccionada en Favoritas o Recientes, la fija o la quita de favoritas (estrella). |
| `Supr` | Menús | Quitar la carpeta de la lista | Quita la carpeta seleccionada de la lista de favoritas o de recientes. |
| `Esc` | Menús | Cerrar el menú | Cierra el menú y devuelve el foco a donde estaba (un clic fuera también lo cierra). |

### Vista Uso de IA y trabajo

Con la vista de uso abierta.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `←/→` | Uso de IA | Cambiar entre Uso de IA y Trabajo | Cambia entre las pestañas «Uso de IA» y «Trabajo» de la vista de uso. |
| `Esc` | Uso de IA | Quitar el filtro de agente o volver | Quita el filtro de agente si lo hay; si no, cierra la vista y vuelve a lo anterior. |

### Panel de sesiones

Con la pestaña «Panel» activa.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `↑/↓/Enter` | Panel | Elegir una sesión e ir a su terminal | En el Panel, elige una sesión con las flechas y con Enter pasa a su terminal. |

### Este manual

Con el manual abierto.

| Atajo | Dónde actúa | Qué hace | Explicación |
|---|---|---|---|
| `↑/↓/RePág/AvPág/Inicio/Fin` | Manual | Desplazarse por el manual | Recorre el manual: flechas línea a línea, RePág y AvPág por páginas, Inicio y Fin al principio o al final. |
| `Esc` | Manual | Cerrar el manual y volver | Cierra el manual y devuelve el foco a donde estaba (también la × de su pestaña). |

### Cuadros de diálogo y campos de nombre (informativo)

Los cuadros de confirmación (cerrar, eliminar, sobrescribir…) se manejan con el teclado: `Tab` o `←`/`→` cambian de botón (con `Shift+Tab` hacia atrás), `Enter` o `Espacio` pulsan el botón elegido y `Esc` cancela. En el campo de nombre del árbol (renombrar con `F2`, archivo nuevo con `Ctrl+N`) `Enter` confirma y `Esc` cancela; dentro del campo funcionan las flechas, `Inicio`, `Fin`, `Supr`, `Retroceso` y `Ctrl+A`/`Ctrl+C`/`Ctrl+X`/`Ctrl+V`. En los avisos con botones del estado vacío (por ejemplo «Volver a comprobar»), `Tab` pasa de un botón a otro y `Enter` o `Espacio` lo pulsa.

### Atajos de readline y del shell (informativos)

Dentro de una terminal, casi todo lo que pulsas va directo a bash (o a otro shell) y a los programas. AGCIA **no intercepta** estas teclas; se explican aquí porque son las que más se usan y porque algunas coinciden con atajos de AGCIA que solo funcionan fuera del terminal. No forman parte de la lista de atajos de AGCIA.

- `Ctrl+A` / `Ctrl+E`: ir al principio o al final de la línea que escribes.
- `Alt+B` / `Alt+F`: retroceder o avanzar una palabra (por eso `Alt+F` no abre el menú Archivo desde la terminal).
- `Ctrl+←` / `Ctrl+→`: saltar por palabras en bash.
- `Ctrl+W`: borrar la palabra anterior. `Ctrl+U` borra hasta el principio de la línea y `Ctrl+K` hasta el final.
- `Ctrl+R`: buscar en el historial de comandos; `Ctrl+P` y `Ctrl+N` (o `↑` y `↓`) recorren el historial.
- `Ctrl+L`: limpiar la pantalla. `Ctrl+C`: interrumpir el programa en ejecución. `Ctrl+D`: cerrar el shell (en una línea vacía).
- `Tab`: completar nombres. `Esc` y luego `.` (o `Alt+.`): pegar el último argumento del comando anterior.
- `Ctrl+Z`: suspender el programa y volver al shell (se reanuda con `fg`).
- Dentro de `claude`: `Esc` interrumpe, `Esc Esc` abre el historial para retroceder, `Shift+Tab` cambia de modo y `Shift+Enter` (o `Alt+Enter`) escribe un salto de línea sin enviar.
