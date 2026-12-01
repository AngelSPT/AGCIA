# 125 — md_view: saltar a la línea exacta dentro de elementos altos
**Objetivo:** La búsqueda del manual (y cualquier salto a ancla) deja visible la coincidencia aunque esté dentro de un elemento alto (elemento de lista con bloque de código, tabla larga, código largo), a cualquier zoom; y la rueda vertical sobre una tabla desbordada desplaza en vertical, no en horizontal.
**Origen:** QA 123 (docs/qa/123.md) O1 y O2. Ejemplo: buscar «backward-word» a zoom 32 → contador 1 de 1 pero la coincidencia queda fuera de la vista.
**Referencias:** `crates/agm-ui/src/md_view/{mod,search,layout}.rs`, `manual_view.rs`; story 102, 109, 123.
**Alcance:** calcular el desfase vertical de la coincidencia dentro del elemento (línea de código, fila de tabla, línea envuelta del párrafo) con las medidas reales del layout y desplazar a (elemento, desfase); la rueda vertical sobre tablas/código desbordados solo desplaza en horizontal con Mayús o con rueda horizontal.
**Criterios de aceptación**
- Given zoom 32 y búsqueda «backward-word», Then la coincidencia queda visible.
- Given tabla de 200 filas y coincidencia en la 180, Then visible tras el salto.
- Given rueda vertical sobre tabla desbordada, Then desplaza el documento en vertical.
- `scripts/check.sh` verde; prueba con entrada real.
