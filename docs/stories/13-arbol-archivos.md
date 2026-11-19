# 13 — Árbol de archivos por pestaña
**Objetivo:** panel de árbol que respeta `.gitignore` y se refresca solo.
**Cubre:** FR-5.
**Dependencias:** 08, 12.
**Alcance — incluye:** `TreeView` en `agm-ui`; carpetas WSL vía helper; carpetas Windows vía `ignore`+`notify` en proceso; expandir/colapsar perezoso; evento de apertura de archivo (para 14). **No incluye:** edición, git.
**Criterios de aceptación**
- Given repo WSL de ~20 k ficheros, When abro la pestaña, Then el árbol aparece y no lista entradas ignoradas.
- Given crear/borrar un archivo desde un terminal, Then el árbol lo refleja en < 1 s.
- Given una carpeta Windows, Then se refresca igual sin helper.
**Cómo verificar:** manual con `touch`/`rm`; `cargo.exe test -p agm-core tree::`; cronómetro de evento.
**Notas de arquitectura:** architecture §2 (Helper); PRD §5 MVP.
