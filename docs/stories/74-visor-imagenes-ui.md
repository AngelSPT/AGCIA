# 74 — Visor de imágenes: modo imagen del visor
**Objetivo:** Al abrir un archivo de imagen soportado, el visor muestra la imagen (ajustar/100 %/zoom/desplazamiento) en lugar del texto, con carga en segundo plano, errores claros, recarga externa y liberación de memoria.
**Cubre:** FR-55, FR-56.
**Referencias:** architecture §11.4 (encaje, lectura en dos fases, vista, liberación y recarga), R38, R39, R41; S132, S145–S147, S158, S160, S162–S165.
**Dependencias:** 69 (barras en dos ejes), 70 (misma zona de `code_view.rs`), 73 (núcleo `imgview`).
**Paralelizable con:** 72 (ola 3; `code_view/` frente a `term_view.rs`/`main.rs`, sin solape).
**Archivos a tocar:** `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/image.rs` (nuevo), `crates/agm-ui/src/code_view/extwatch.rs`, `crates/agm-ui/src/viewer.rs`, `crates/agm-core/src/shortcuts.rs`, `docs/manual-usuario.md`, `crates/agm-theme/src/*` (`image.checker_a/b`)
**Alcance — incluye:**
- `CodeView` gana `body: Text | Image(ImagePane)`; reutiliza cabecera, icono (FR-40), `set_git` (FR-48), cierre, foco, `FileWatchHub` y vista previa con clic simple (S132: cada apertura crea una entidad; la anterior se suelta y su tarea muere ⇒ la decodificación obsoleta se descarta). `auto_edit` y `can_edit` excluyen el modo imagen igual que `binary` (story 55; S147: nunca edición, cursor ni guardado).
- Lectura en dos fases en hilo de fondo (`viewer::load`: WSL `HelperPool::read_file`, Windows `std::fs`): 64 KiB para firma, `total` y dimensiones; si > 50 MB o 100 MP ⇒ mensaje con tamaño, «Abrir como texto» (`force_text`) y «Mostrar en el árbol»; si no, lectura completa (`max = 50 MB`) y decodificación con `agm-core::imgview`. «Cargando…» si tarda. Errores: «No se puede mostrar esta imagen: …» con «Abrir como texto».
- `RenderImage::new(Frame)` y `img(ImageSource::Render(arc))` (sin `ImageAssetLoader`); `cx.drop_image(arc, None)` al sustituir y en `cx.on_release`.
- Vista: «Ajustar» por defecto (escala = min(1, cabe)), 100 %, zoom ×1,25 entre 10 % y 800 %; Ctrl+rueda con zoom alrededor del cursor; desplazamiento por arrastre del ratón, rueda, Mayús+rueda y barras de la 69 en AMBOS ejes (solo aquí; en el editor sigue fuera, S142); imagen centrada si cabe; ajedrezado con `canvas` y quads de 16 px de los tokens `image.checker_a/b`, solo bajo el rectángulo visible.
- Cabecera: nombre, icono, git, «W×H · 1,2 MB» (y «mostrada a W×H» si se redujo), % de zoom y botones `control` (FR-44) ajustar/100 %/+/−.
- Atajos `+`, `-`, `0` (ajustar) y `1` (100 %) sin modificadores con el foco en el visor de imagen (nuevo `Scope` si hace falta): añadirlos al registro `agm-core::shortcuts` y a la «Guía de atajos» de `docs/manual-usuario.md` (con Ctrl+rueda y la sección de imágenes) para mantener el test de sincronía de la 67 en verde.
- Recarga externa (story 68): en modo imagen no hay sucio que proteger ⇒ recarga silenciosa en hilo de fondo con generación, conservando modo y escala y acotando el desplazamiento; mismo SHA no hace nada; `Deleted` ⇒ banda «borrado en disco» existente, sin guardar.
**No incluye:** edición/anotación de imágenes; animación de GIF/WebP (S165); tif/tiff/avif (S164: siguen como binario); medición de RAM/NFR (75).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Memoria: textura grande y buffers (R38); `drop_image` efectivo al cerrar (FR-56 AC4; **Windows real**).
2. 50 MB por el pipe del helper retrasan árbol y git (R39).
3. Que el modo imagen no active edición, cursor IBeam ni guardado (story 55) y que la vista previa no acumule pestañas (S132).
4. DPI/escala, nitidez del 100 % y ajedrezado (**Windows real**).

**Criterios de aceptación**
- Given cada formato soportado (png, jpg/jpeg, gif, webp, bmp, ico, svg) abierto con clic doble, Intro, paleta, Ctrl+P o clic simple (vista previa, S132), Then el visor muestra la imagen, con transparencias sobre ajedrezado, sin cursor de edición ni posibilidad de escribir/guardar (FR-55 AC1/AC5).
- Given la cabecera, Then muestra nombre, icono, decoración git y «ancho×alto · tamaño legible» (FR-55 AC2).
- Given ajustar/100 %/+/−, botones, atajos `+ - 0 1` y Ctrl+rueda, Then cambia la escala (10–800 %); a 100 % una imagen mayor que la vista se desplaza por arrastre, rueda y barras en ambos ejes (FR-55 AC3).
- Given la misma imagen en una ruta WSL y en una de Windows, Then el resultado es idéntico (FR-55 AC4).
- Given clics simples sucesivos en distintas imágenes y archivos de texto, Then la vista previa reemplaza a la anterior sin acumular pestañas y la decodificación obsoleta se descarta (FR-55 AC6).
- Given un SVG con `<script>` o referencias externas, Then se rasteriza sin ejecutar ni cargar nada (FR-55 AC7).
- Given una imagen de ~30 MB, Then la UI responde durante la carga con «Cargando…» (frame p99 normal) (FR-56 AC1).
- Given un archivo de 60 MB, un PNG truncado y un `.png` con texto, Then muestran el mensaje claro con «Abrir como texto» y no bloquean ni cierran la app (FR-56 AC2).
- Given sobrescribir la imagen desde fuera, Then se actualiza en ≤ 2 s sin banda y conserva zoom; borrarla muestra «borrado en disco» (FR-56 AC3, story 68).
- Given cerrar la pestaña de una imagen grande, Then la RAM vuelve a la línea base ±10 MB (FR-56 AC4; **Windows real**).
- Given el registro de atajos, Then el test de sincronía con el manual pasa con `+ - 0 1` y la sección de imágenes del manual.
- Given tokens nuevos (`image.checker_a/b`), Then `no_literals` y los pares de contraste pasan; sin literales de color en `agm-ui`.
- Given el visor con barras visibles en reposo, Then 0 wakeups y 0 temporizadores vivos; el divisor del visor (story 57) sigue ganando en su zona; el arrastre de archivos a terminal (story 61), copy-mode/recuperar (story 52) y la edición automática de texto (story 55) no cambian.
- Given Windows real (WSL y Windows), Then se comprueba cada formato, el 100 % nítido, DPI 125/150 %, zoom con Ctrl+rueda y barras con ratón real; anotar en `docs/qa/74.md`.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.4, R38, R39, S158–S165.

## 🔗 Relacionado
[[55-editor-siempre-edicion-e-ibeam]] · [[62-decoracion-git-arbol-y-visor]] · [[68-recarga-externa-editor]] · [[69-barra-nucleo-y-arbol]] · [[70-barra-editor-manual-uso]] · [[73-imagen-nucleo-decodificacion]] · `docs/prd.md` §2d · `docs/architecture.md` §11
