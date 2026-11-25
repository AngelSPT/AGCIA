# Story 73 — Visor de imágenes: núcleo (notas del Dev)

Fecha: 2026-11-25. Rama del worktree, commit de implementación `857b810`.

## Resultado en Windows real (AC 9)
- `cargo.exe test -p agm-core --lib imgview` en la copia `C:\Users\angel\dev\agm-d73` (MSVC): **24 passed, 0 failed** (0,95 s),
  los mismos 24 tests que en WSL (1,7 s en debug). Sin diferencias de plataforma: mismas muestras, mismos píxeles, mismos
  errores. El caso de `href` a archivo local usa una ruta Windows (`C:\…\secreto.png`) y tampoco se carga.
- `scripts/check.sh` (AGM_WIN_DST=…\agm-d73): build Windows del workspace OK; tests WSL OK (agm-core lib 435/435);
  agm-theme OK; agm-core sin gpui (0); `cargo deny check`: advisories ok, bans ok, licenses ok, sources ok.
  La 1.ª pasada falló en `dead_pane::un_proceso_vivo_que_falsifica_la_linea…` (test de tmux con socket propio, flaky
  conocido, D3 de QA 43; ajeno a esta story); la 2.ª pasada completa salió con código 0.

## Cargo.lock
Solo dos aristas nuevas en `agm-core` (`image`, `resvg`); **ningún paquete nuevo**. `image 0.25.10` con
`default-features = false` y png/jpeg/gif/webp/bmp/ico; `resvg 0.46.0` con las mismas features que gpui
(`text`, `system-fonts`, `memmap-fonts`, `raster-images`), que reexporta `usvg`, `tiny_skia` y `fontdb`.

## Decisiones de implementación
- SVGZ (gzip) se rechaza como no soportado: `usvg::Tree::from_data` lo descomprime sin tope (bomba de gzip).
- XML del SVG: `roxmltree` con DTD permitido (Illustrator usa entidades), `nodes_limit` 1 M y sin `entity_resolver`
  (entidades externas no se cargan). La bomba de entidades la corta roxmltree («entity reference loop»).
- `data:` dentro del SVG: solo png/jpeg/gif/webp con firma igual al mime y ≤ 4096 de lado / 16 MP declarados
  (tiny-skia/resvg los decodifican sin límites). `image/svg+xml` y `text/plain` no ráster ⇒ ignorados.
- **Presupuesto de filtros (R40)**: resvg no se puede abortar y `feMorphology` radio 50 sobre 1024² tardó ~43 s en
  release (radio 500 = horas). Antes de rasterizar se estima el coste de cada primitiva (área de lienzo × factor por
  tipo, calibrado en release) y se rechaza con `SvgTooComplex` si supera ~3 s o si una región de filtro supera 32 MP.
- Fase 1: si la cabecera no cabe en los 64 KiB (EXIF grande, ICO con entradas al final) `dims = None` y se
  comprueba en la fase 2 con `check_limits` antes de asignar.
- Salida: `Decoded::bgra` en BGRA con alfa recto (como `swap_rgba_pa_to_bgra` de gpui), lista para `Frame::new`.

## No verificado aquí
- Mediciones NFR / RAM de 100 MP (story 75).
- Texto SVG con las fuentes del sistema (`system_fonts()`/`preload_fonts()`): los tests usan un `fontdb` vacío.
- Integración en la UI, DPI/escala real del SVG (story 74).
