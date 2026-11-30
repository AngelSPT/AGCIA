# 123 — md_view sigue el zoom de fuente
**Objetivo:** El manual (y cualquier `md_view`) escala su tipografía y espaciados con el zoom de fuente de la app (`agm_ui::zoom`, story 105: Ctrl++/−/0), como hacía el manual cuando se mostraba en `CodeView`.
**Origen:** condición de QA 109 (docs/qa/109.md): `md_view` lee la escala tipográfica de `cx.theme()` (`&'static Theme`) en más de 10 puntos; escalar exige un factor en la API de pintado.
**Referencias:** `crates/agm-ui/src/md_view/`, `manual_view.rs`, `zoom.rs`, PRD FR-84, FR-92.
**Dependencias:** 102, 105, 109.
**Alcance:** factor `zoom::size()/13` aplicado a tamaños de texto, alturas de línea y espaciados de `md_view` (sin `Theme` escalado con fugas); la caché de alturas/medidas se invalida por (generación de tema, zoom); el índice y la barra de búsqueda del manual también escalan; sin coste en reposo.
**Criterios de aceptación**
- Given el manual abierto, When Ctrl++ ×3, Then texto, código, tablas e índice crecen proporcionalmente; Ctrl+0 vuelve a 13.
- Given zoom 8 y 32, Then sin solapes ni pánico; la búsqueda y los saltos a sección siguen siendo exactos.
- Given cambio de zoom, Then se conserva la sección visible.
- `scripts/check.sh` verde; capturas a 8/13/24.
