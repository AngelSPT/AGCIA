# 58 — Ajuste de línea (soft wrap) en visor/editor
**Objetivo:** Ajustar líneas al ancho del editor con `WrapMap` puro y mapeo visual↔lógico.
**Cubre:** FR-43 (b).
**Dependencias:** 57, 55.
**Paralelizable con:** 54 (otra cadena); no con 57 en la misma sesión.
**Archivos a tocar:** `crates/agm-core/src/{wrap(nuevo),lib}.rs`, `crates/agm-ui/src/code_view.rs`, `crates/agm-ui/src/code_view/editing.rs`
**Alcance — incluye:**
- `agm_core::wrap::WrapMap` (puro): líneas lógicas → tramos por columnas (ancho en celdas, ancho mixto/multibyte), corte en espacio si cabe.
- `code_view.rs`/`editing.rs`: `uniform_list` sobre filas visuales; número de línea solo en el primer tramo; sin `hscroll` con wrap; clic/selección/cursor/RePág por `to_logical`/`to_visual`.
- Recalcular solo la línea editada o al cambiar el ancho útil (bounds de la lista, sin temporizador); conservar la línea lógica superior visible.
- Por defecto en `.md`, `.txt` y sin extensión (S91); Alt+Z por archivo y preferencia global `wrap_default_code=false`.
**No incluye:** wrap de líneas > 2000 caracteres (siguen cortadas).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Propiedad `to_logical(to_visual(p)) == p` con multibyte y ancho mixto (R28).
2. 100 % y 200 % de DPI.

**Criterios de aceptación**
- Given un `.md` con una línea de 500 caracteres, Then se ve completa sin scroll horizontal a 100 % y 200 % de DPI.
- Given redimensionar el divisor, Then se reajusta en ≤ 1 frame y se mantiene la línea superior visible.
- Given conmutar el wrap, Then cursor y selección se conservan.
- Given clic, selección y RePág sobre líneas ajustadas, Then apuntan al carácter correcto (test multibyte/ancho mixto).
- Given los atajos de FR-21/34, Then no regresionan.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.3 (S100), R28.

## 🔗 Relacionado
[[34-edicion-ligera]] · `docs/prd.md` §2c · `docs/architecture.md` §10

## Añadido por el orquestador (QA 54 O1)
- En el tema de resaltado (`theme_from_tokens`, agm-core/src/viewer.rs) añadir reglas para `entity.name.tag` (etiquetas HTML/XML) y `entity.other.attribute-name` (atributos), con tokens existentes y contraste ≥ 4,5:1; test: un `.html` produce color distinto para etiqueta, atributo y texto.
