# Story 74 — Visor de imágenes: modo imagen del visor (notas del Dev)

Fecha: 2026-11-25. Rama del worktree (`worktree-agent-a8d2b3afa000f7128`), `master` fusionado (sin cambios: ya al día).

## Qué se hizo
- **Modo del `CodeView`** (`code_view/image.rs`, campo `img: Option<ImagePane>`; `None` = texto): reutiliza cabecera, icono,
  git, «×», foco, `FileWatchHub` y la vista previa con clic simple. `kind_of(path)` decide al construir; la carga arranca en el
  primer `render` (necesita `window.scale_factor()` para el SVG).
- **Sin edición nunca (story 55/S147)**: `auto_edit = false`, `begin_edit` sale si `is_image()`, `can_edit`/«Editar» excluidos,
  el `on_key_down` del modo imagen solo atiende `+ - 0 1` (también `=` y los del teclado numérico) y Esc; `Ctrl+E`, `Alt+Z`,
  `Ctrl+S` y texto no hacen nada. Cursor: nunca IBeam (Arrow; `OpenHand/ClosedHand` en Windows gpui los pinta como flecha).
- **Lectura en dos fases** (`agm_core::imgload`, puro y probado en WSL): `viewer::read_bytes` (refactor de `viewer::load`;
  WSL = `HelperPool::read_file`, Windows = `std::fs`) con 64 KiB → `imgview::header` → completo (`READ_CAP` = 50 MB) →
  `decode`/`decode_svg(bytes, escala)`. Hilo propio `agm-imagen`; el `RenderImage` se crea en ese hilo; la UI solo lo instala.
  Generación por carga (obsoleta ⇒ descartada); visor soltado ⇒ `this.update` falla y la imagen no llega al atlas.
- **Helper**: `READ_FILE_CAP` 16 MiB → 50 MiB (la arquitectura asume 50 MB por el helper; con el helper viejo un archivo de
  16–50 MB da el mensaje claro `ShortRead` «reinstálalo con scripts/install-helper.sh»). **Requiere reinstalar el helper.**
- **Vista** (`imgload::View`, probada): Ajustar (min(1, cabe)), 100 % = 1 px de la imagen ORIGINAL por px de pantalla (nítido
  con DPI; SVG = tamaño intrínseco en px CSS, rasterizado a la escala del monitor), ×1,25 entre 10 % y 800 %, zoom alrededor del
  puntero, desplazamiento acotado, centrado si cabe. Ctrl+rueda = 1 paso por muesca. Arrastre con Capture (sigue fuera de la
  vista). Barras de la story 69 en los dos ejes (fuente `ImgScroll`); no se tocó `scrollbar.rs`.
- **Pintado**: `canvas` + `paint_image(bounds, img_bounds, …)` (solo la parte visible del tile) con origen ajustado a píxel
  de pantalla; ajedrezado de 16 px con `image.checker_a/b` solo bajo el rectángulo visible.
- **Cabecera**: «W×H · 1,2 MB [· mostrada a W×H] · N %» y botones `control` Ajustar / 100 % / − / + (con ≥ 440 px de ancho).
- **Errores**: «No se puede mostrar esta imagen: …» + «Abrir como texto» (`force_text`: suelta la textura y abre por el camino
  de texto; como cualquier texto, entra en edición automática si procede); si es por tamaño, además «Mostrar en el árbol»
  (`CodeEvent::Reveal` → `TreeView::reveal`: despliega y selecciona sin abrir, muestra el árbol y le da el foco).
- **Recarga (story 68)**: en modo imagen `reload_in_place` relee en segundo plano conservando zoom y desplazamiento; sello
  `DiskStamp` del archivo completo también cuando no es imagen válida (si no, cada foco lo releería); sin sello si es
  demasiado grande (no se vigila). `Deleted` ⇒ banda «Borrado en disco».
- **Liberación**: `cx.drop_image(arc, None)` al sustituir (recarga, «Abrir como texto») y en `cx.on_release`.
- **Tokens** `image.checker_a/b` (#262626/#333333, decorativos con motivo; `Token::all` 104→106).
- **Atajos**: `Scope::Image` («Visor de imágenes») con `+`, `-`, `0`, `1`, `Ctrl+rueda`, `Esc`; manual: sección «Imágenes»
  en «Visor y editor» y tabla «Visor de imágenes» en la guía (tests de sincronía en verde en Windows).
- **Ganchos de prueba** (`test-hooks`): `iz:in|out|fit|actual`, `itext`, `istate`.

## Tests
- WSL: `cargo test -p agm-core --lib` 446 passed (8 nuevos de `imgload`), `agm-helper`, `agm-theme` OK.
- Windows: `cargo test -p agm-ui --features test-hooks` 82 passed (incluye sincronía registro↔manual).

## e2e en Windows real (release `--features test-hooks`, helper propio `/tmp/agm-d74/agm-helper`, escala 100 %)
Arnés `bench/dev74-in.ps1` (derivado de dev70; ahora exige primer plano Y ventana bajo el puntero del propio PID antes de cada
pulsación/rueda: había otra instancia de prueba —story 72— robando el primer plano). Muestras generadas con PIL.
| Caso | Windows (`C:\…\agm-d74-files`) | WSL (`/tmp/agm-d74/files`) |
|---|---|---|
| png (alfa) / jpg / gif / webp (alfa) / bmp / ico / svg (texto, `<script>` y `href` http ignorados) | OK | OK, mismas dimensiones y tamaños |
| 100 % nítido: tira de píxeles alternos blanco/negro exacta (`pix`) | OK | — |
| `+`/numérico/`plus`, `-`, `0`, `1`, botones Ajustar/100 %/−/+ | OK (195 %, 156 %, 80 %…) | OK |
| Ctrl+rueda (1 muesca = ×1,25 tras corregir: Windows da 3 «líneas»/muesca) | OK (90 %→113 %) | — |
| Arrastre para mover, barra horizontal arrastrada | OK | — |
| `.png` con texto, PNG truncado, 60 MB | mensaje + «Abrir como texto» (y «Mostrar en el árbol» en 60 MB) | igual |
| «Abrir como texto» del `.png` con texto | abre en edición de texto | — |
| `ruido.jpg` 6000×4000 (22,2 MB) | lista en 244 ms, UI sin bloqueo | 294 ms por el helper |
| Sobrescribir desde fuera | recarga < 1 s, sin banda, zoom 125 % conservado | OK |
| Borrar desde fuera | banda «Borrado en disco» | OK |
| Ctrl+E / teclear / Ctrl+S sobre la imagen | nada (ni edición, ni texto al terminal) | — |
| Reposo con imagen abierta | `wakeups=0` en `stats` | — |
| Clic simple = vista previa (sin acumular), doble clic | OK; la carga del visor previo se descarta (sin «lista») | — |
Capturas en `docs/qa/74/*.png`.

## RAM al cerrar (FR-56 AC4) — NO se cumple «línea base ±10 MB» en esta máquina (GPU integrada, memoria compartida)
App recién arrancada: privado 99,5 MB, GPU compartida 35,8 MB. `ruido.jpg` 6000×4000:
| Paso | privado | GPU compartida |
|---|---|---|
| abrir (1.ª) | 377 MB | 217 MB |
| cerrar | 286 MB | 124 MB |
| abrir (2.ª) | 469 MB | 309 MB |
| cerrar | 377 MB | 216 MB |
| abrir/cerrar (3.ª) | 469 / 377 MB | 309 / 216 MB |
La copia en CPU (`RenderImage`, ~92 MB) se libera siempre al cerrar y la textura sale del atlas (−92 MB de GPU en cada cierre),
pero el controlador D3D11 retiene hasta ~180 MB de memoria compartida (staging de `UpdateSubresource` y la textura liberada,
reutilizados en la siguiente apertura: no crece con más ciclos). Opciones para la 75: `IDXGIDevice3::Trim()` tras soltar
texturas grandes (gpui no lo expone), bajar el tope de textura (R38) o subir la imagen por bandas.

## No verificado
- DPI 125/150 % (no se cambió la escala del sistema del usuario); la aritmética de `base_size` está probada.
- Mediciones NFR (story 75). Ctrl+rueda en panel táctil (`ScrollDelta::Pixels`, 50 px por paso).
