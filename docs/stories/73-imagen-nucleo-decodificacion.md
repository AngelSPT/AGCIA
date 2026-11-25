# 73 — Visor de imágenes: núcleo de detección y decodificación
**Objetivo:** Lógica pura y probada en WSL para detectar, dimensionar, limitar y decodificar imágenes (incluido SVG seguro) sin tocar la UI.
**Cubre:** FR-55 (base), FR-56 (límites y robustez).
**Referencias:** architecture §11.4 (detección, lectura en dos fases, decodificación, SVG seguro), R38, R39, R40; S145–S147, S159–S161, S164, S165.
**Dependencias:** —.
**Paralelizable con:** 70 (ola 2; `agm-core::imgview` frente a `code_view.rs`).
**Archivos a tocar:** `crates/agm-core/src/imgview.rs` (nuevo) y `lib.rs`, `crates/agm-core/Cargo.toml`, `Cargo.lock`, `deny.toml` (solo si procede), `crates/agm-core/tests/fixtures/img/*` (muestras pequeñas)
**Alcance — incluye:**
- `kind_of(ext)` (png/jpg/jpeg/gif/webp/bmp/ico/svg, sin distinguir mayúsculas; tif/tiff/avif ⇒ no soportado, S164) y confirmación por firma (`image::guess_format`; SVG = `<svg` en los primeros 4 KiB tras BOM, prólogo o comentarios); si la firma es de otro formato soportado, se decodifica por la firma.
- Dimensiones de cabecera con `ImageReader::into_dimensions` sobre los primeros 64 KiB; `check_limits(total, w, h)` (50 MB / 100 MP, S146) devuelve un motivo tipado.
- Decodificación: `image 0.25` con `default-features = false` y solo png/jpeg/gif/webp/bmp/ico (subconjunto de las de gpui; sin crates nuevos en `Cargo.lock`), `image::Limits` contra bombas, primer fotograma de GIF/WebP, entrada mayor de ICO (S165), reducción con `imageops::resize` (Triangle) si el lado > 8192 o > 32 MP con la nota «mostrada a W×H», conversión RGBA → BGRA lista para `RenderImage`; `catch_unwind` ⇒ error tipado.
- SVG seguro: `usvg`/`resvg 0.46` con `Options{resources_dir: None, image_href_resolver}` que solo acepta `data:` ráster (png/jpeg/gif/webp), sin rutas, URL ni SVG anidado; `fontdb` del sistema perezoso; archivo ≤ 10 MB; rasterizado a tamaño intrínseco × escala (parámetro) con lado ≤ 4096.
- Errores con mensaje claro «No se puede mostrar esta imagen: …» (corrupto, truncado, contenido que no es la imagen, demasiado grande).
**No incluye:** UI, lectura por helper/WSL, zoom, caché de texturas (74); edición de imágenes.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Bombas de descompresión y 100 MP (≈ 400 MB transitorios) (R38).
2. SVG hostil: filtros caros, anidamiento, `<script>`, `xlink:href` a archivos/URL (R40).
3. Licencias y `cargo deny` con `image`/`usvg`/`resvg` (S159).

**Criterios de aceptación**
- Given muestras mínimas de png (con transparencia), jpg, gif, webp (con transparencia), bmp, ico y svg, Then cada una se detecta, reporta dimensiones y decodifica con píxeles esperados (FR-55 AC1).
- Given extensiones en mayúsculas o una firma que contradice la extensión, Then se resuelve por firma; tif/avif ⇒ no soportado.
- Given un PNG truncado, un `.png` con contenido de texto y un archivo vacío, Then devuelven error tipado con mensaje claro, sin pánico (FR-56 AC2).
- Given > 50 MB o > 100 MP (declarados en cabecera, sin decodificar), Then `check_limits` rechaza con tamaño y motivo; una cabecera mentirosa no provoca asignación descontrolada.
- Given una imagen con lado > 8192 o > 32 MP, Then se reduce conservando proporción y se informa «mostrada a W×H».
- Given SVG con `<script>`, `href` a archivo local, a URL, SVG anidado, filtros pesados y profundidad excesiva, Then no se ejecuta nada, no se leen recursos externos y termina dentro de los topes (AC7 de FR-55; test).
- Given GIF/WebP animados e ICO multientrada, Then se obtiene el primer fotograma y la entrada mayor.
- Given `cargo deny` y `Cargo.lock`, Then no entran crates nuevos distintos de los esperados y las licencias pasan.
- Given Windows real, Then `imgview` compila y las muestras pasan igual (sin diferencias de plataforma); anotar el resultado en `docs/qa/73.md`.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 75). QA valida contra el PRD §2d y architecture §11, no solo que funcione.
**Notas de arquitectura:** §11.4, R38–R40, S159–S161.

## 🔗 Relacionado
[[14-visor-codigo]] · [[74-visor-imagenes-ui]] · `docs/prd.md` §2d · `docs/architecture.md` §11
