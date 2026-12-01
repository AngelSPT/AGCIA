---
titulo: Checklist manual único y vivo
creado: 2026-11-29
ultima-revision: 2026-11-29 (story 97, cierre v1.6)
---
# Checklist manual (único y vivo)

Reúne **todo lo que el arnés no puede ejercitar** (clic y teclado físicos, escritorio real, DPI, arranque en frío, OLE/Explorador, ojo humano) y que sigue pendiente de v1 a v1.6, incluidas las condiciones de las QA 84–98 y 87b. **Sustituye** a las listas por versión de `docs/v1-*-resultados.md` (§4/§6/§7): esas listas quedan como historial; **aquí se tacha y aquí se añade**. Cada versión nueva añade sus puntos en la sección que corresponda y marca el origen entre corchetes; al comprobar uno, se pasa a `[x]` con fecha y resultado (una línea) o se abre un defecto.

Preparación común (una vez):
1. `bash scripts/install-helper.sh` en WSL (necesario para `stat`, cwd del panel, árbol incremental `tree_depth`, barra fluida, fsops, `copied_flags`); luego `agm-helper install-hooks` solo si faltan los 9 eventos `# agm-managed` (deja `settings.json.agm-bak`).
2. Instalar el `agcia.exe` de la versión a comprobar. Para los puntos marcados **(hooks)** hace falta la build `--features test-hooks` (`AGM_TEST_SCRIPT`), nunca la instalada.
3. Para los de tmux/hyperlinks (**OSC 8**): reiniciar el servidor tmux de `-L agm` (solo el de AGCIA; no tus sesiones propias) para que cargue `tmux/agm.conf`.

Leyenda del origen: `[v1]`…`[v1.5]` = `docs/v1-*-resultados.md`; `[QA nn]` = `docs/qa/nn.md`; `[97]` = esta story. «Decide» = el resultado cambia el plan.

## A. Decisiones pendientes (primero)
- [ ] **Clic en el toast de Windows enfoca la sesión (decide la story 96)** `[v1 4.4][QA 31][QA 87 §5][QA 87b]`. Con la **build test-hooks**: `AGM_TEST_SCRIPT=toast:0` (o `panic_bg`) con una sesión externa; hacer clic **en el banner**, **en el centro de notificaciones** y con la app al fondo y minimizada. Anotar si **enfoca la ventana y la pestaña/panel de origen**. Si NO enfoca → abrir la story 96 (plan B `agcia://`, FR-76). Mirar también el aspecto del banner y del toast de aviso de pánico. **Decide.**
- [ ] **«No molestar» (FR-88)** `[QA 112]`: con el interruptor activo (barra de estado «No molestar», paleta o Ajustes) provocar un aviso real (`AGM_TEST_SCRIPT=toast:0` o una sesión `claude`): NO sale banner; desactivarlo y repetir: sale. **Clic físico en el banner** (con la app al fondo y minimizada, y desde el centro de notificaciones): ventana al frente, pestaña y panel de la sesión activos. QA 112 no pudo automatizar el banner (no es accesible por UIA y Windows no volvió a mostrar banners repetidos del mismo tag). Comprobar también que el aviso ya en el centro de notificaciones no desaparece al activar «No molestar».
- [ ] **Arranque en frío real (NFR-1)** `[v1 4.2][v1.1][97]`: reiniciar Windows, no abrir nada más y ejecutar `bench\cold.ps1` (o cronometrar a mano); anotar ventana visible y primer prompt. Ningún release lo ha medido en frío real (solo «templado», ver `docs/v1-6-resultados.md`).

## B. Instalación y sistema
- [ ] **`wsl --shutdown` real** `[v1 4.2][v1.1 4.2]`: cada pestaña vuelve con `claude --continue` (aviso ~2 s) **sin ventanas de consola** (FR-32, mirando la pantalla). No se automatiza (mataría las sesiones WSL del equipo).
- [ ] **Hooks** `[v1 4.1][v1.1 4.1][v1.2]`: `agm-helper install-hooks` deja `.bak` y 9 eventos `# agm-managed`; `uninstall-hooks` revierte. Con el binario final.
- [ ] **Helper antiguo → nuevo** `[v1.4 11][v1.5 8]`: con un helper anterior el árbol/enlaces/lotes degradan sin error (más lento, sin `~`/cwd; «K de N completados; se detuvo…» y no borra el origen al cortar); tras reinstalar, se completa el lote, `~/…` y las relativas del cwd resuelven.
- [ ] **tmux < 3.4** (si tienes uno) `[v1.5 9]`: sin advertencias al arrancar el servidor de AGCIA; todo funciona salvo OSC 8.
- [ ] **Reinicio real con `state.json`** `[QA 93]`: con pestañas y layouts abiertos, **cerrar con Alt+F4** (y con el botón, la barra de tareas y `taskkill` sin `/F`) y reabrir: pestañas, layout, divisores y activa se conservan (`save_now` + espera ≤ 2 s). Apagar/matar con `/F` pierde solo lo último (esperado). El arnés usa `--socket` efímero y no persiste: solo se puede ver con el estado real.
- [ ] **Apertura asíncrona real** `[QA 94]`: abrir carpetas (menú Archivo, recientes, selector nativo, arrastrar, `--open a --open b --open c`): la pestaña «abriendo…» aparece al instante; **aspecto** de «abriendo…» y del error («Reintentar»/«Cerrar») con una ruta inexistente y con WSL parado (`wsl --terminate`); se persiste en `state.json` solo al completarse; ventana visible antes de resolver ninguna ruta.
- [ ] **Arranque escalonado** `[QA 95]`: con 10 paneles `claude` restaurados, la pestaña activa muestra su prompt antes que las demás y nada se queda en «arrancando» >3 s; cerrar la app o `Ctrl+Shift+K/W` con paneles en cola no deja basura.
- [ ] **Pánico a mitad de frame de render** `[QA 87b O2]`: con la build **(hooks)** `panic_bg` y, si se puede, uno en el render: la app sigue, queda traza en `%LOCALAPPDATA%\agm\logs\agm.log`, un único aviso por tormenta.

## C. Teclado y ratón físicos
- [ ] Teclas muertas y AltGr (040A/080A) en paleta, visor y editor; `Alt+F`/readline en el terminal; `Ctrl+Shift+O` (menú Archivo), selector nativo «Abrir carpeta…» (cancelar, nueva, ya abierta), `Ctrl+Shift+L`, `Ctrl+Shift+X` `[v1 4.3][v1.1 4.3][v1.1]`.
- [ ] **Barra de título propia** `[v1 4.5][v1.1 6]`: arrastre y doble clic, Snap/Win+Flechas, Alt+Espacio físico, cursores de borde, barra de tareas oculta, borde 1 px/Narrador, aspecto de la «×».
- [ ] **Cursor IBeam** en visor/editor; flecha en cabecera, gutter y divisor; mano en botones `[v1.2 2]`.
- [ ] **Divisores** árbol↔principal y editor↔terminal (ratón y `Ctrl+Alt+←/→`), doble clic = ancho por defecto, se recuerdan; en su borde manda el divisor, no la barra `[v1.2 3][v1.3 7]`.
- [ ] **`Alt+Z`** (ajuste de línea) frente al overlay de NVIDIA (si choca, reasignar o desactivar el overlay) `[v1.2 11]`. Opcional: si molesta la «C» al pulsar `Ctrl+Alt+←/→` en bash, `~/.inputrc`: `"\e[1;7C": forward-word`, `"\e[1;7D": backward-word` `[v1.2 14]`.
- [ ] **Modo copia al teclear** `[QA 91 O1]`: rueda → modo copia → teclear «ls» + Intro ejecuta `ls` sin Esc (sale del modo y entrega la tecla); Esc/flechas/RePág siguen como antes; `Ctrl+Shift+R` recupera.
- [ ] **Cierre con la PTY atascada** `[QA 91 §3]`: con un programa que no drena (p. ej. `cat` bloqueado por un pipe) y un pegado grande (> 1 MiB), cerrar la pestaña/app no se cuelga; el pegado grande avanza sin congelar la UI.
- [ ] **Sin regresiones del ratón** `[v1.5 12][v1.4 13]`: clic simple (vista previa), doble/triple clic, selección con arrastre y `Mayús`, rueda, clic derecho, `Ctrl+rueda`, pegado, barra de desplazamiento, `F2`, `Ctrl+N`, `Supr`, pegar una captura.

## D. Terminal, `claude` real, tmux
- [ ] **Ctrl+clic con `claude` real y tmux `mouse on`** `[v1.5 1][R48]`: sobre `Read(src/…)`/`Update(…)`/`⎿ ruta:12`: subrayado y mano; el clic abre el archivo en esa línea; **Claude Code no recibe clic**. Probar vim `:set mouse=a` y `htop`: sin modo de ratón colgado tras `Ctrl+clic`, `Ctrl+arrastre` o soltar `Ctrl` entre el down y el up.
- [ ] **Rutas partidas y cajas de TUI** `[v1.5 2][R49]`: ruta/URL larga partida por el wrap o por `claude` → un solo enlace; dos rutas en filas contiguas no se fusionan; en una caja (`│`) solo enlaza lo que existe.
- [ ] **OSC 8 en tmux ≥ 3.4** `[v1.5 3][R54]`: `printf '\e]8;;https://example.org\e\\enlace\e]8;;\e\\\n'` + `Ctrl+clic` abre el destino (no el texto).
- [ ] **Subrayado sin foco / cursor de mano** `[v1.5 4, 10][R55]`: sin foco el subrayado aparece al primer movimiento; tras soltar `Ctrl` sin mover el ratón el subrayado desaparece pero la mano queda hasta el siguiente movimiento (conocido, v1.5 D2).
- [ ] **Destinos de enlace** `[v1.5 5]`: (a) archivo `:línea:col`, (b) imagen (visor), (c) carpeta (se revela en el árbol), (d) URL `https://…` (navegador, sin el `)` final), (e) archivo fuera del proyecto, (f) borrado entre hover y clic (aviso sin cierre), (g) archivo abierto con cambios sin guardar (se conserva el búfer); en proyecto WSL y en uno Windows (`C:\…` en terminal WSL = `/mnt/c/…`).
- [ ] **Ctrl+clic fuera de enlace, menú contextual, modo copia, scrollback, helper lento** `[v1.5 6, 7, 8]`: no hace nada ni llega al programa; con el menú abierto `Ctrl+clic` fuera lo cierra; `Mayús+clic`/clic derecho como siempre; `Ctrl+Mayús+clic` no abre; en modo copia con selección activa abre sin salir; con `/mnt/c` lento la ventana nunca se bloquea.
- [ ] **Terminal con `claude` real y barra** `[v1.3 3]`: conversación larga, subir con rueda y con el pulgar mientras `claude` escribe; soltar abajo y teclear; `Esc`/`Ctrl+Shift+R` en modo copia; 3 terminales divididos y uno maximizado (`Ctrl+Shift+M`), barras independientes. Con el helper antiguo, una vez «Barra de la terminal en modo lento…».
- [ ] **Barra sin parpadeo con salida continua** `[QA 89 P6][v1.3 D1]`: 6 terminales con tmux imprimiendo (`for i in $(seq 1 600); do date; sleep 0.1; done`): la barra de cada terminal **no se enciende y apaga** mientras sigues al fondo; sí aparece al subir, al pasar el ratón y en modo copia.
- [ ] **Forma de texto con combinantes y anchos** `[QA 89 D2]`: `printf 'e\xcc\x81xy\n❤️y\n漢字a\n'` con la fuente real: acentos sobre su letra, `❤️` sin desplazar lo siguiente, CJK a dos celdas; igual tras cambiar tamaño/zoom.
- [ ] **Recuperar terminal** `[v1.2 7]` tras modo copia por rueda o clic derecho (indicador y `Ctrl+Shift+R`); no se pierde el proceso.
- [ ] **Drag a la terminal** `[v1.2 5][v1.4 8]` desde el árbol y desde el Explorador (con/sin Mayús; a shell y a `claude`; 1, 5 y 200 elementos: una línea de rutas sin Intro, tope 256 con aviso).
- [ ] **Recorte real (Win+Shift+S)** `[v1.2 1]`: `Ctrl+V` en el árbol (crea `captura-AAAA-MM-DD-HHMMSS.png`) y en un terminal con `claude` (inserta la ruta sin Intro); clic derecho → Pegar y `Ctrl+Shift+V`.

## E. Árbol, lotes, Papelera, «Abrir con»
- [ ] **Árbol WSL incremental con helper real** `[QA 88]`: crear/borrar/mover carpetas con hijos desde fuera (`mkdir -p`, `mv a/b z/b`), borrar y recrear con otro contenido, symlinks a carpeta (dentro y fuera de la raíz): el árbol converge sin refresco manual y no se pierde ningún cambio visto bajo un symlink.
- [ ] **Gestos y selección en lote** `[v1.4 1–4, 7, 9]`: `Ctrl+clic`/`Mayús+clic`/`Ctrl+Mayús+clic` en árbol Windows y WSL; `Ctrl+A`/`Esc` según el foco; ámbito con dos pestañas (cada una su selección); arrastre de lote («N elementos», `Ctrl` copia); menú contextual de lote; cambios externos y colapso.
- [ ] **Mover/copiar/cortar/borrar en lote** `[v1.4 5, 10, 11]` en Windows, WSL y **entre proyectos**; enlaces simbólicos dentro del lote (ante la duda no borra el origen); errores parciales («K de N completados; fallaron: …») y **cancelar a mitad**.
- [ ] **Papelera real con 2 000 archivos (E4 de v1.4)** `[v1.4 6][97]`: 4 archivos de prueba (un solo diálogo, restaurables) y una carpeta de prueba con ~2 000 archivos `agm-…`: la UI sigue respondiendo y la Papelera no se bloquea; vaciar **solo lo propio**. No se mide con el arnés para no llenar la Papelera del usuario.
- [ ] **Mover 2 000 archivos en Windows (E3 de v1.4)** `[v1.4 E3][97]`: si en uso real hay parones de UI, anotar (en el arnés fue 0 parones, ver `docs/v1-6-resultados.md`).
- [ ] **«Abrir con»** `[QA 98 §7]`: clic derecho real sobre un archivo: submenú **junto al borde derecho e inferior** de la ventana; clic dentro y fuera del submenú; **foco del árbol** tras cancelar «Elegir otra aplicación…»; abrir con Fotos un `.png` de un proyecto WSL; carpeta apagada de la distro (toast de error). No abre el Bloc de notas por ti.
- [ ] **Explorador de Windows y OLE** `[v1.1 4][v1.4 8]`: copiar en el árbol → pegar en el Explorador; arrastrar del árbol a una carpeta del Explorador y a VS Code (solo probado con el Explorador); soltar archivos del Explorador en el árbol y en una zona con barra; `Esc` a mitad de un arrastre; proyecto WSL (`\\wsl.localhost\…`) y `Ctrl+A` de una carpeta grande; cortar en el árbol WSL una carpeta con enlaces y pegarla en Windows: «…el origen se conserva».

- [ ] **Orden natural del árbol y clic en el vacío** `[QA 118]`: carpeta con `08-a … 117-a`: orden 08, 9, 10, 99, 100, 117 (carpetas primero; con helper antiguo la UI reordena igual); con un archivo seleccionado, clic izquierdo bajo las filas: ninguna fila resaltada y `Ctrl+V` pega en la raíz; sin regresión de clic simple/doble, `Ctrl`/`Mayús+clic`, arrastrar filas, renombrar en línea y clic derecho en el vacío (menú raíz).
- [ ] **Aviso de ocultos por ignore** `[QA 119]`: pegar una imagen (`captura-*.png`) o crear un archivo que un `.gitignore`/exclude oculta: el pie del árbol muestra el aviso de que queda oculto; revisar el texto y que desaparezca.
- [ ] **Botón «Recargar» del árbol y `F5`** `[QA 120]`: clic real en el botón (icono de recarga) y `F5` con el foco en el árbol relistan sin perder selección/expansión; también en el menú del espacio vacío; tras cambios externos y con el helper caído/reconectando.

## F. Editor, visor, panel, manual
- [ ] **Editor/manual/uso con ajuste de línea** `[v1.3 2]`: `.md` largo con `Alt+Z`/`Alt+Shift+Z` (la barra se recalcula), redimensionar, cursor y pulgar; igual en el manual (`F1`), el panel de uso (`Ctrl+Alt+U`) y el Panel.
- [ ] **Árbol con barra** `[v1.3 1]`: aparece/desaparece al expandir/colapsar, pulgar, canal, `Shift`+clic, teclado y rueda, menú contextual y arrastre cruzando la franja.
- [ ] **Imágenes** `[v1.3 4–6]`: un archivo de cada formato (png con transparencia, jpg, gif, webp, bmp, ico, svg) en WSL y Windows; imagen grande (6000×4000), > 50 MB o > 100 MP (mensaje con «Abrir como texto»/«Mostrar en el árbol»); PNG corrupto; SVG con texto; zoom (`+ - 0 1`, botones, `Ctrl+rueda`, `Shift+rueda`, arrastre, barras; nitidez al 100 %); sobrescribir/borrar una imagen abierta desde fuera (se recarga / «Borrado en disco»).
- [ ] **RAM tras cerrar una imagen grande (D3 de v1.3)** `[v1.3 D3][97]`: con una imagen ≥ 32 MP, el controlador D3D11 retiene ≈ 2 × la textura (acotado, no crece con más ciclos); si molesta, bajar `TEX_MAX_PIXELS` (ver `docs/v1-6-resultados.md`).
- [ ] **Panel de uso, Panel global y Ayuda** `[v1.2 8, 9][v1 4.3]`: `Ctrl+Alt+U` con datos reales y el helper reinstalado (7/30/90/Todo, «Trabajo»); selección con teclado y ratón en el Panel; `F1` (desde cualquier foco) y `Alt+H` fuera del terminal; leer el manual.
- [ ] **Recarga de archivo abierto** `[v1.2 10]`: sin cambios y `claude` lo edita (recarga silenciosa); con cambios sin guardar (banda «El archivo cambió en disco»); borrado desde fuera.
- [ ] **Bandeja de permisos con `claude` real** `[v1 4.4]`: permitir/denegar, expira a ~55 s, responder en el terminal, `acceptEdits`/auto sin bandeja; «Ir al terminal» < 300 ms; sin toast con la pestaña enfocada. Sesión externa real (`alicia-agent`): fila operable, «sin confirmar», Descartar `[v1.1 7]`.

## G. Aspecto
- [ ] **DPI distinto de 100 %** (125–200 % y mixto) `[v1.1 6][v1.2 12][v1.3 8][v1.4 12][v1.5 11]`: divisores, cabeceras, botones, recortes, barras (grosor y agarre), imágenes y SVG al 100 %, resaltado de selección, fantasma «N elementos», subrayado y clic sobre rutas con wrap y caracteres anchos, barra de título.
- [ ] **Colores e iconos** `[v1.2 4]`: iconos del árbol por tipo, botones más visibles, colores git (verde nuevo, naranja modificado, rojo borrado, atenuado ignorado; letra y color en la cabecera del visor); maximizar y navegar (`Ctrl+Shift+M`, `AvPág/RePág`).
- [ ] **Aprobar capturas** `[v1 4.6][v1.1 8]`: `docs/qa/37/` y `docs/qa/` (31–68, 89) con el criterio «limpio, elegante, software/IA/desarrollo»; `docs/qa/capturas-29/fix-d3-d4-panel.png` antes de publicar.

## Historial de revisiones
- 2026-11-29 (story 97): documento creado a partir de `docs/v1-1…v1-5-resultados.md`, `docs/v1-resultados.md` y las condiciones de QA 84–98 y 87b. Los puntos de v1.6 son los de las secciones A, B (reinicio, apertura, escalonado, pánico), C (modo copia, PTY atascada), D (barra sin parpadeo, combinantes) y E («Abrir con», árbol incremental, orden natural/ocultos/Recargar de las 118–120).
