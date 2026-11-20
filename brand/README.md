# Marca AGCIA

Identidad del programa (decisión del usuario 2026-11-20, `PROJECT-STATE.md` S24).
Lienzo de diseño: https://claude.ai/artifact/38hYAP72R1r8j3JAcsKSnK (página «AGCIA · marca final»).

## Concepto
Marca «`<A>`»: los corchetes de una etiqueta de código (software) encierran una «A» (desarrollo, la letra
inicial de AGCIA) cuyo travesaño es una neurona (IA).

## Paleta (solo estos tres colores)
| Color | Hex | Uso |
|---|---|---|
| Beige arcilla | `#D9A07A` | La «A» y acentos. Entre el naranja arcilla de Claude y un arena moderno. No usar para texto pequeño sobre blanco (contraste insuficiente). |
| Negro | `#111111` | Fondo del icono, texto y corchetes sobre fondo claro. |
| Blanco | `#FFFFFF` | Corchetes y neurona sobre fondo oscuro, fondos claros. |

## Tipografía
- **Space Grotesk** 700 para el nombre (`AGCIA`, siempre en mayúsculas).
- **JetBrains Mono** para lemas, etiquetas técnicas y código.
Ambas con licencia SIL OFL (Google Fonts).

## Archivos
| Archivo | Uso |
|---|---|
| `logo/agcia-marca-fondo-oscuro.svg` / `-fondo-claro.svg` | Marca sola, a partir de 48 px. |
| `logo/agcia-marca-pequena-fondo-oscuro.svg` / `-fondo-claro.svg` | Marca a 32 px o menos: sin neurona y con trazo más grueso. |
| `logo/agcia-logo-fondo-oscuro.svg` / `-fondo-claro.svg` | Marca + nombre. El texto es `<text>` y necesita Space Grotesk instalada; para imprenta o web pública, convertirlo a trazos. |
| `logo/agcia-icono-app.svg` / `-pequeno.svg` | Icono de la app (cuadrado negro redondeado); el pequeño para ≤32 px. |
| `icons/agcia-{16,24,32,48,64,128,256}.png` | Icono rasterizado; 16–32 usan la versión pequeña. |
| `icons/agcia.ico` | Icono de Windows multi-tamaño (16–256) para el `.exe` y la ventana. |
| `canvas/` | Fuentes del lienzo de diseño (`.dc.html` + `canvas.json`) con las rutas exploradas. |
| `generar.py` | Regenera SVG, PNG e `.ico` desde una única geometría: `python3 brand/generar.py` (requiere Pillow). |

## Reglas de uso
- Margen libre alrededor de la marca: al menos la altura de un corchete dividida entre dos.
- Tamaño mínimo: 16 px (versión pequeña). La neurona solo a partir de 48 px.
- No cambiar los colores, no añadir sombras ni degradados, no rotar ni deformar.
- Sobre fondo beige: corchetes y neurona en negro, «A» en blanco (ver el lienzo).

## Pendiente
- Convertir el texto de `agcia-logo-*.svg` a trazos.
- Comprobar que «AGCIA» no choca con marcas o proyectos existentes.
- (Hecho, story 17) Icono en el `.exe` (`crates/agm-app/build.rs`), ventana y barra de tareas; ejecutable `agcia.exe`.
