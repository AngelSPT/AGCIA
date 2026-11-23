# AGCIA v1 — Dirección visual (UX)

Estado: propuesta para aprobación del usuario (puerta estética, S32c). Alimenta `agm-theme` (story 21) y la maqueta del panel (story 29). Solo tema oscuro. Contrastes WCAG 2.x calculados sobre sRGB. «Texto» ≥ 4,5:1; «componente» ≥ 3:1.

## 1. Principios (la elegancia como regla de trabajo)
1. **Una sola cosa destaca por pantalla.** Si dos elementos compiten, el secundario baja a `fg.secondary`/`muted`. Jerarquía por tono y peso, nunca por color ni tamaño excesivo.
2. **Menos elementos.** Cada pieza debe justificar su sitio: sin etiquetas redundantes, sin contenedores dentro de contenedores, sin separadores donde basta el espacio.
3. **Espacio generoso.** Relleno interior mínimo `s3` (12 px) en tarjetas/diálogos, `s4`–`s5` entre grupos. Densidad solo en listas (árbol, paleta).
4. **Línea, no volumen.** Bordes de 1 px; sin degradados, sin sombras decorativas, sin transparencias para «efecto». La sombra existe solo bajo overlays para separarlos del fondo.
5. **El beige `#D9A07A` es escaso y significa «aquí y ahora»:** foco de controles, selección, pestaña activa, letra/palabra coincidente y «esperando permiso». Nunca rellena superficies grandes ni se usa en texto sobre claro.
6. **El color nunca va solo.** Todo estado = glifo + texto + color (también para daltonismo); el estado «trabajando» es estático (S35).
7. **Sobrio y técnico.** Sin emojis; iconos de trazo fino (1,5 px, extremos redondeados, rejilla 16 px), monocromos en gris; esquinas pequeñas (4/6/10); microcopy corto, en español, sin exclamaciones.

## 2. Paleta (tema oscuro, `u32` RGB)

### Fondos (de más hondo a más alto; subir un nivel = más cerca del usuario)
| Token | Hex | Uso |
|---|---|---|
| `bg.base` | `#111111` | Ventana, barra de pestañas, barra de estado, terminal, visor, lienzo del panel (= negro de marca) |
| `bg.surface` | `#171717` | Árbol, cabecera del visor y de cada panel, tarjetas |
| `bg.raised` | `#1E1E1E` | Pestaña activa, hover sobre surface, bloque de comando en bandeja |
| `bg.overlay` | `#262626` | Paleta, menús, diálogos, hover sobre tarjetas |
Regla de hover: sube un nivel (surface→raised, raised→overlay). Scrim de diálogo: `#000000` al 55 %.

### Bordes
| Token | Hex | Uso | Contraste |
|---|---|---|---|
| `border.subtle` | `#222222` | Guías de sangría, divisor de cabecera | decorativo (1,19:1 s/base) |
| `border.default` | `#2E2E2E` | Separadores de paneles, tarjetas, overlays | decorativo (1,39:1) |
| `border.strong` | `#6E6E6E` | Botones, campos, chips, arrastre de separador | 3,70 s/base · 3,52 s/surface · 3,27 s/raised · 2,97 s/overlay (ver nota) |
Nota: dentro de overlay los controles usan además texto/fondo propio (el contorno no es el único indicador); el diálogo/paleta no dependen de `border.strong`. Los separadores son decoración (WCAG 1.4.11 no aplica).

### Texto
| Token | Hex | base | surface | raised | overlay |
|---|---|---|---|---|---|
| `fg.primary` | `#EDEDED` | 16,13 | 15,31 | 14,24 | 12,93 |
| `fg.secondary` | `#B4B4B4` | 9,11 | 8,65 | 8,04 | 7,30 |
| `fg.muted` | `#909090` | 5,91 | 5,6 | 5,22 | 4,74 |
`muted` es el mínimo legible: nunca más tenue (ni siquiera «deshabilitado»; se expresa con `muted` + sin hover).

### Acento, foco y selección
| Token | Hex | Contraste / uso |
|---|---|---|
| `accent.base` | `#D9A07A` | 8,33 s/base · 7,91 s/surface · 7,35 s/raised · 6,67 s/overlay. Barra de pestaña activa, marcador de selección (2 px), texto de coincidencia, borde del botón Permitir |
| `accent.hover` | `#E6B895` | 10,48 s/base. Hover del acento |
| `accent.on_accent` | `#111111` | 8,33 sobre `accent.base` (texto sobre relleno beige, p. ej. cursor) |
| `accent.text` | `#D9A07A` | Solo sobre fondos oscuros (≥ 6,67). **Prohibido sobre blanco (≈ 2,3:1)** |
| `focus` | `#D9A07A` | Anillo 1 px (panel enfocado) o 2 px interior (controles); ≥ 3:1 en todos los fondos |
| `selection` | `#2D2520` | Fila seleccionada (acento al 14 % sobre base). `fg.primary` 12,84 · `fg.secondary` 7,25 · `fg.muted` 4,71 |
| `selection.terminal` | `#322721` | Texto seleccionado en terminal/visor. `fg.primary` 12,39 · `fg.muted`/`syntax.comment`/`punct` 4,54 · visible sobre `bg.base` 1,30:1. *Motivo (story 21, QA obs. 3):* el `#3D3028` original (acento 22 %) dejaba muted/comment/punct a 3,98:1; mismo tono y matiz al 82 % de luminosidad cumple 4,5:1 sin perder la selección visible. |

### Estados semánticos (apagados, sin neón; `tint` = color al 12 % sobre `bg.surface`)
| Token | `fg` | contraste fg s/base · s/surface | `tint` | fg s/tint |
|---|---|---|---|---|
| `status.ok` (Done) | `#8DB48E` | 8,14 · 7,73 | `#252A25` | 6,30 |
| `status.warn` (avisos, truncado) | `#D8B45C` | 9,53 · 9,05 | `#2E2A1F` | 7,23 |
| `status.error` (Error) | `#E07A6E` | 6,45 · 6,13 | `#2F2321` | 5,19 |
| `status.info` (WaitingInput) | `#7FA6CC` | 7,40 · 7,02 | `#23282D` | 5,82 |
| `status.working` (Working) | `#8FB3B0` | 8,31 · 7,89 | `#252A29` | 6,41 |
| `status.waiting` (WaitingPermission) | `#D9A07A` | 8,33 · 7,91 | `#2E2723` | 6,47 |
`fg.primary` sobre cualquier `tint`: ≥ 12,2. Ended y Unknown no tienen color propio: `fg.muted`.

### Terminal (fondo `#111111`; texto `#EDEDED` 16,13; cursor `#D9A07A` 8,33)
| # | Hex | Contraste | # | Hex | Contraste |
|---|---|---|---|---|---|
| 0 negro | `#3A3A3A` | 1,66 *excepción* | 8 negro br. | `#737373` | 3,98 (3,06 s/selección terminal; antes `#6E6E6E`, 2,84) |
| 1 rojo | `#E07A6E` | 6,45 | 9 rojo br. | `#EE9488` | 8,30 |
| 2 verde | `#8DB48E` | 8,14 | 10 verde br. | `#A6C9A6` | 10,36 |
| 3 amarillo | `#D8B45C` | 9,53 | 11 amar. br. | `#E6C77E` | 11,54 |
| 4 azul | `#7FA6CC` | 7,40 | 12 azul br. | `#9BBCDB` | 9,54 |
| 5 magenta | `#B99BC9` | 7,73 | 13 magenta br. | `#CDB4DA` | 10,01 |
| 6 cian | `#7FB5B0` | 8,22 | 14 cian br. | `#9CCBC6` | 10,58 |
| 7 blanco | `#C8C8C8` | 11,29 | 15 blanco br. | `#EDEDED` | 16,13 |
Excepción documentada (§8.1): el «negro» ANSI (0) se usa como fondo de selección de programas y no como texto; se fija en `#3A3A3A` para que sea distinguible del fondo. El resto ≥ 3:1.

### Sintaxis (sin beige; fondo `#111111`; sin cursivas: la fuente mono no las trae)
`comment #909090` 5,91 · `keyword #B7A3D1` 8,25 · `string #A3BE8C` 9,26 · `number #D6B27A` 9,45 · `function #8FB3D9` 8,65 · `type #8FB3B0` 8,31 · `constant #E0907F` 7,61 · `punct #909090` 5,91. Todos ≥ 4,5 también sobre `selection` (≥ 4,7), `selection.terminal` (≥ 4,54) y `bg.surface`.

## 3. Tipografía
Familias: `ui` = Space Grotesk (400/500/700); `mono` = JetBrainsMono Nerd Font Mono (400/700; sin 500, sin cursiva). Marca «AGCIA» siempre en mayúsculas, Space Grotesk 700. Sin mayúsculas forzadas ni espaciado de letras en la UI.
| Token | px / interlínea | Peso | Dónde |
|---|---|---|---|
| `xs` | 11 / 16 | 400 ui | Barra de estado, ruta secundaria en paleta, marca de tiempo |
| `sm` | 12 / 18 | 400 ui · 400 mono | Etiquetas de estado, descripción en vacíos, texto de botón, números de línea, bloque de comando |
| `base` | 13 / 20 | 400/500 ui · 400 mono | Árbol, pestañas, filas de sesión, cuerpo de diálogo, **código del visor** (mono 13 / 20) |
| `md` | 14 / 22 | 500 ui | Nombre de proyecto en tarjeta, entrada de la paleta |
| `lg` | 16 / 24 | 500 ui | Título de diálogo/vacío |
| `xl` | 20 / 28 | 700 ui | Título de página («Panel»), marca en vacío inicial |
Terminal: mono 13 / 18 de celda (geometría en `theme-allow.txt`). Negrita solo 700 mono para el terminal; en la UI el énfasis es 500. Etiquetas técnicas (rutas, comandos, ramas, atajos) en `mono`.

## 4. Espaciado, radios, bordes, elevación, movimiento
- **Espaciado** `s1..s6` = 4, 8, 12, 16, 24, 32 px. Alturas: barra de pestañas 36; pestaña 28; barra de estado 24; fila de árbol 24; fila de paleta 28; fila de sesión 28; botón 28; cabecera del visor 32.
- **Radios** `sm 4` (botones, chips, filas, pestañas) · `md 6` (tarjetas, bloques) · `lg 10` (paleta, diálogos). Paneles del terminal sin radio.
- **Bordes** 1 px siempre. Foco 1 px acento en paneles; 2 px interior en controles. Marcador de selección/pestaña activa: barra de 2 px acento.
- **Elevación** (solo overlays): nivel 1 (menús) `bg.overlay` + borde `default` + sombra `0 8 24 #000000 al 45 %`; nivel 2 (paleta, diálogo) igual + `0 16 48 #000000 al 55 %`. Ninguna otra sombra.
- **Movimiento:** `fast 90 ms` (cambio de fondo en hover, color de pestaña) y `base 150 ms` (aparición de paleta/diálogo/toast interno: solo opacidad 0→1, sin desplazamiento), ease-out. **No se anima:** estado «trabajando», redimensión de paneles, desplazamiento, aparición de filas, cursor, anillo de foco (instantáneo). Sin spinners ni pulsos. Con «reducir animaciones» de Windows todo = 0 ms (cambio instantáneo).
- Barras de desplazamiento: 6 px, pulgar `#3A3A3A` con radio 3, visibles al hover/scroll.

## 5. Especificación por pantalla

**Ventana y barra de título (S54, FR-26, story 38; la maqueta `Workspace`/`Componentes` manda).** Sin barra nativa: barra propia de **32 px** (`bg.base`, borde inferior `subtle`) encima de la barra de pestañas de 36 px (sin cambios). De izquierda a derecha: marca «<A>» en mono 14/700 (corchetes `fg.muted`, «A» `accent.base`; clic = menú del sistema), nombre del proyecto activo en `base 13` `fg.secondary` con elipsis («AGCIA» si la pestaña activa es «Panel»; zona arrastrable, doble clic = maximizar/restaurar) y tres botones de **46×32** con glifos de trazo 1,5 (caja de 10 px; minimizar, maximizar/restaurar, cerrar) dibujados con tokens, sin fuentes de iconos. Estados: reposo glifo `fg.muted`; minimizar/maximizar hover `bg.raised` + `fg.primary`, pulsado `bg.surface`; **cerrar** hover `status.error.tint` + glifo `status.error`, pulsado el mismo fondo con borde interior de 1 px `status.error` (sin rojo de sistema, mantiene NFR-8); ventana inactiva: marca y nombre a `fg.muted`. Sin animación en reposo. Conserva sombra y esquinas redondeadas de Windows 11 y un borde de 1 px (`border.default`, dibujado por DWM). Fondo de ventana `bg.base` (sin destello al abrir). Icono de la marca (versión pequeña) en la barra de tareas; título de ventana del sistema «AGCIA — {proyecto}». *Reversa (R13):* `AGM_TITLEBAR=native` vuelve a la barra nativa oscura de S43.

**Barra de pestañas** (36 px, `bg.base`, borde inferior `subtle`). Pestaña 28 px, `px s3`, radio 4, `base 13`, ancho 120–200, texto truncado con elipsis. Inactiva: transparente, `fg.secondary`. Hover: `bg.raised`, `fg.primary` (90 ms). Activa: `bg.raised`, `fg.primary` 500, barra inferior de 2 px `accent`. Cerrar «×» (trazo 1,5, 12 px) visible solo en hover/activa, `muted`→`primary`. Botón «+» 28×28 igual que cerrar. **Estado de sesión** (solo si es el estado del proyecto, S8): glifo 10 px a la derecha del título: Working (`working`), WaitingPermission/WaitingInput/Error (su color) y nada en Done/Ended/Unknown. Aviso transitorio (`notice`): texto `sm` `status.warn` a la derecha de la barra, sin caja.

**Paneles y foco.** Cada panel lleva una **cabecera** de 28 px (`bg.surface`, borde inferior `subtle`, `sm`): glifo de estado + nombre (`claude`/`bash`); el estado de sesión llega con el panel global (story 29). Panel con el foco: borde 1 px `border.strong` (gris `#6E6E6E`, como la maqueta aprobada; el acento no marca paneles); sin foco: 1 px `bg.base` (sin línea). Separadores: 1 px `border.default`, zona de captura 5 px; hover: `border.strong`; arrastrando: `accent`. Sin radio. Contenido de terminal con padding `s2` (8) a la izquierda/derecha.

**Barra de estado** (24 px, `bg.base`, borde superior `subtle`, `xs 11`, `secondary`, `px s3`). Izquierda: ruta del proyecto (mono) y rama git (`· main`, M/A/? en `muted`). Derecha: resumen de sesiones («2 en espera» en el color del estado) y, con visor, línea:columna y codificación. Separación `s4`, sin iconos ni separadores. Sin barra de estado en estados vacíos.

**Árbol** (240 px, `bg.surface`, borde derecho `default`). Fila 24 px, `px s2`, `base 13`. Sangría 12 px por nivel, **sin guías** (la maqueta aprobada no las dibuja; S46, story 25). Chevron `xs 11` `muted` (Nerd Font; sin ella ▸/▾); icono de tipo en caja de 14 px (`widths.icon`) con el glifo a 18 px (`widths.icon_glyph`: la Nerd Font *Mono* encoge los glifos), **monocromo `fg.muted`** (`fg.secondary` en la fila seleccionada); glifos Nerd Font para carpeta, carpeta abierta, archivo y rs/py/xml/md/json/toml/sh; sin Nerd Font no hay icono de tipo; nada de colores por lenguaje. Carpetas `fg.primary`, archivos `fg.secondary`. Hover `bg.raised`. Seleccionada con foco: `selection` + barra 2 px acento a la izquierda (el relleno la compensa, el contenido no se mueve), texto `primary`; sin foco: `bg.raised` sin barra. Vacío: ver más abajo.

**Visor.** Cabecera 32 px `bg.surface`, borde inferior `subtle`: nombre en fuente de interfaz `primary` 500 (`base`), carpeta relativa a la raíz en mono `xs muted`; a la derecha «Lenguaje · N líneas · solo lectura» (`xs muted`) y «×» para cerrar. Cuerpo `bg.base`, mono 13/20, `s3` de aire sobre la primera línea. Números de línea: mono 12, `fg.muted`, alineados a la derecha, ancho = dígitos + `s4`, sin línea de separación. Aviso de truncado: franja bajo la cabecera, `status.warn.tint`, texto `sm` `status.warn`, sin icono ni borde («Archivo truncado: se muestran X de Y KB»).
**Visor en modo edición (story 34).** Solo lectura por defecto; «Editar» (acción de texto `xs muted` en la cabecera, o `Ctrl+E` con el foco en el visor) pasa a edición. Cabecera: «Lenguaje · codificación · EOL · N líneas» + «modo edición» (`secondary`) + «● modificado» (`accent.text`, solo si hay cambios sin guardar) + «Guardar» (solo modificado) + «Solo lectura» + «×». Cursor = barra de `borders.marker` en `terminal.cursor` (sin parpadeo: NFR-6); selección `terminal.selection`; aviso bajo la cabecera con la franja de truncado (`status.error`/`status.info`). Los diálogos (conflicto con el disco, «¿Guardar los cambios de «x»?», finales de línea mezclados, Windows-1252, carácter no representable) reutilizan el de cerrar pestaña (story 23): nivel 2, `widths.dialog`, velo `scrim`, botones secundarios, el que descarta o sobrescribe en `status.error.fg`; Esc = cancelar. El foco inicial es siempre la salida segura (Cancelar; «Guardar» en «¿Guardar los cambios?»).

**Paleta Ctrl+Shift+P** (overlay nivel 2, 560 px de ancho, a 15 % del alto, radio 10, sin scrim; clic fuera la cierra). Campo 44 px con lupa (Nerd Font, `muted`; sin ella, sin lupa), texto `md 14` ui `fg.primary`, marcador «Buscar archivo…» `muted`, cursor de 2 px en acento, y a la derecha el contador «N resultados» (`xs muted`, solo con consulta y resultados); borde inferior `default`. Filas 28 px, `px s3`: nombre `base 13` `secondary`, directorio `xs 11` mono `muted` a la derecha; letras coincidentes en peso 500, `fg.primary` en filas no activas y `accent.text` solo en la fila activa (maqueta). Fila activa: `selection` + barra 2 px acento, nombre `primary`. Máx. 8 filas visibles. Pie de 28 px con borde superior `default`: «↑↓ moverse · Enter abrir · Esc cerrar» (`xs muted`). Sin resultados: «Sin coincidencias» `sm secondary`, centrado en la fila; mientras indexa, «Indexando…».

**Estados vacíos** (columna centrada, ancho máx. 360, `bg.base`, sin tarjeta, sin ilustraciones salvo la marca). Estructura: título `lg 16/500 primary` · una frase `sm 12 secondary` · acción. La acción es un chip de atajo (mono 12, borde `strong`, radio 4) o un botón. Casos: *Sin proyectos* — marca AGCIA 48 px (sin tocar colores), «Abre una carpeta de proyecto», chip `Ctrl+Shift+T`. *Proyecto sin sesión* — «Sin sesión de Claude», acción «Iniciar sesión». *Sin archivo abierto* (zona del visor) — solo «Selecciona un archivo del árbol» `sm muted`, sin acción. *Helper no instalado / sin hooks* — «Falta el helper en WSL», comando en bloque mono (`scripts/install-helper.sh` / `agm-helper install-hooks`) con botón «Copiar» secundario. *Árbol vacío o ilegible* — una línea `muted` en el árbol.

**Botones.** 28 px, `px s3`, radio 4, `sm 12/500`. *Primario*: relleno `accent.base`, texto `#111111`, hover `accent.hover`; uno por vista como máximo. *Secundario*: transparente, borde `strong`, texto `primary`; hover `bg.raised`. *Ghost*: sin borde, `secondary`. Foco de teclado: anillo 2 px `focus`.

**Diálogo de confirmación** (nivel 2, 400 px, radio 10, padding `s5` 24, scrim 55 %). Título `lg`; cuerpo `base 13` `secondary` (máx. 2–3 líneas, consecuencia concreta: «Se cerrarán 3 sesiones de terminal»); acciones a la derecha, separadas `s2`: Cancelar (secundario, foco inicial) y confirmar (secundario con borde y texto `status.error` si destruye; primario si no). Nunca botón rojo relleno. Esc cancela.

**Panel global (FR-12/24).** Ocupa el cuerpo (como vista propia, ver decisión 3). Título «Panel» `xl`, a la derecha el recuento («2 requieren atención» `sm`, color del estado más alto). Rejilla de tarjetas, ancho 320–420, hueco `s4`, margen `s5`; orden por prioridad (permiso, error, espera, trabajando, terminado), luego nombre; sesiones externas en una sección «Externas» (título `sm muted`, tarjetas atenuadas sin acento).
- **Tarjeta:** `bg.surface`, borde `default` 1 px, radio 6, padding `s4`. Cabecera: nombre del proyecto `md 14/500 primary` a la izquierda; a la derecha glifo + etiqueta del estado resumen (`sm`, color del estado). Subcabecera `xs muted` mono: rama · fase `agf`. Debajo, una **fila por sesión** (28 px): glifo 12 px, nombre de la sesión `base primary`, etiqueta de estado `sm` en su color y hora absoluta `xs muted` («desde 14:32»), alineada a la derecha. Hover tarjeta: `bg.overlay` solo en la fila; clic en la tarjeta/fila = ir a ese panel.
- **Glifos y etiquetas (trazo 1,5 px, 12 px, estáticos):** Working ◐ «Trabajando» · WaitingPermission ◆ «Permiso» · WaitingInput ○ «Espera» · Done ✓ «Terminado» · Error ✕ «Error» · Ended – «Cerrada» · Unknown ? «Desconocido». Colores: ver tabla de estados; Ended/Unknown en `muted`.
- **«Esperando permiso»:** la tarjeta gana barra izquierda de 2 px `status.waiting`, la cabecera pasa a `status.waiting.tint` y aparece la **bandeja** dentro de la tarjeta (no hay ventana aparte): línea «Permiso · Bash» (`sm`, herramienta en 500), bloque con el comando/ruta resumido (mono 12/18, `bg.base`, radio 4, `s3` de padding, 2 líneas máx., elipsis, texto plano), antigüedad absoluta («pedido a las 14:32:07») `xs muted`, y dos botones alineados a la derecha: **Denegar** (secundario) y **Permitir** (secundario con borde y texto `accent`; **no relleno**, para evitar aprobar por inercia; ninguno es acción por defecto con Enter). Con varias peticiones, apiladas con borde `subtle` entre ellas. Resuelto: la barra y el tinte se desvanecen en 150 ms (o 0). Expirado (55 s) o plan B2: texto «Responde en el terminal» `secondary` y botón ghost «Ir al terminal».
- **Vacío:** «Sin sesiones activas» + frase; si faltan hooks, la acción de instalación (chip/bloque como arriba).

**Notificación (toast de Windows, S34).** No se estiliza (la dibuja el sistema), pero el contenido sí: icono de la app (negro/beige de marca), título «AGCIA · {proyecto}», cuerpo una línea: «Permiso pendiente: Bash» / «Esperando tu respuesta» / «La sesión terminó con error»; sin emojis ni signos de exclamación; clic = enfocar el panel. Un solo toast por sesión+estado.

## 6. Decisiones abiertas (para el usuario)
1. **¿«Esperando permiso» usa el beige de marca (recomendado) o un ámbar propio?** Beige: coherente con «aquí y ahora» y con una paleta más corta; riesgo: se parece al foco. Mitigación: foco = anillo, permiso = glifo ◆ + barra + etiqueta. Alternativa: ámbar `#E0A458`, más distinto pero más ajeno a la marca y cercano a `warn`. **Recomiendo beige.**
2. **Barra de título: nativa en oscuro (recomendado) o propia.** *(Decidido por el usuario en S54: propia; ver §5 y la story 38.)* Nativa: menos riesgo (arrastre, Snap, accesibilidad ya resueltos) y cero mantenimiento; se fija modo oscuro y color de rótulo `#111111` (Windows 11). La propia añadiría una zona más de rediseño y de bugs en GPUI. Se revisa en v2. **Recomiendo nativa.** *(Superada: el usuario eligió propia, S54.)*
3. **Dónde vive el panel global: pestaña fija «Panel» a la izquierda de las pestañas (recomendado) o columna lateral siempre visible.** La pestaña da espacio para las tarjetas y la bandeja sin robar ancho al terminal; el contador de atención se ve igualmente en la barra de estado y en la propia pestaña (glifo). La columna fija quita ~320 px al terminal. **Recomiendo pestaña fija** (atajo por definir en la story 29).

## 7. Notas para el implementador
- Cada color de este documento mapea 1:1 a un campo de `Theme`; los porcentajes (`tint`, scrim, sombras) se precalculan como `u32` RGB(A) en el crate.
- `PAIRS` mínimos: todo `fg.*` sobre los 4 fondos; `accent.text`/`focus`/`status.*.fg` sobre base, surface, raised y su `tint`; `syntax.*` sobre base y `selection`; `border.strong` (componente, 3:1) sobre base/surface/raised; `fg.muted` sobre `selection` (4,71); `fg.*`, `syntax.*` y `terminal.fg` sobre `selection.terminal` (texto 4,5:1) y ANSI 1–15 sobre `selection.terminal` (3:1). La matriz completa vive en `tests/contrast.rs` (`matriz_ux`).
- Story 32: la barra de estado añade, tras la ruta (separación `s4`), la rama en mono `secondary` con los recuentos `M n · A n · ? n · ↑n ↓n` en `muted` (o «sin cambios»; «git n/d» sin git), y la insignia `fase · feature` en `secondary` con `completadas/total` en `muted` (maqueta `Workspace`; la caja con borde de la tarjeta del panel queda para la story 29). Marcas del árbol: letra mono `xs` a la derecha de la fila, `M` `status.warn`, `A` `status.ok`, `?` `muted`; un punto `muted` en las carpetas que contienen cambios. La maqueta no dibuja marcas en el árbol: es decisión de la 32, para revisión de QA/usuario.
- Story 23: la barra de estado (ruta del proyecto y nº de sesiones; sin rama git ni resumen hasta las stories 29/32), el diálogo de confirmación al cerrar y el marco ya usan estos tokens. **Selección del terminal (decisión con capturas, `docs/qa/capturas-23/`):** se mantiene `#322721` con el texto en su propio color (no `fg.primary`): es visible (tinte beige sobre el negro) y conserva los colores ANSI/sintaxis; antes la selección invertía el vídeo.
