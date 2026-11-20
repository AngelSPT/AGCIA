# 32 — Integración `agf` y marcas de git en la UI
**Objetivo:** mostrar la fase/feature de `agf` por proyecto y consumir en la UI el git del helper.
**Cubre:** FR-16; presentación de FR-11 (rama en barra de estado/pestaña, marcas M/A/? en el árbol).
**Dependencias:** 27 (git), 23 (marco), 25 (árbol). Hito v1-07.
**Alcance — incluye:**
- El core lee `PROJECT-STATE.md` de la raíz del proyecto (`ReadFile` en WSL, `fs` en Windows) y extrae `**Feature activa:**`, `**Fase:**` y el recuento de la tabla por estado; se relee cuando un `FsEvent` toca ese archivo (sin trama nueva, S39). Parser tolerante: faltan campos = sin insignia.
- Insignia de fase/feature en la pestaña y/o la tarjeta del panel, con tokens.
- Rama y recuento en la barra de estado; marcas M/A/? en el árbol (tope 2000 rutas); «n/d» si no hay git.
- Nada obliga a migrar el estado del usuario ni a modificar `PROJECT-STATE.md`.
**No incluye:** coste/tokens (FR-14, v2).
**Criterios de aceptación**
- Given un proyecto con `PROJECT-STATE.md`, Then se ve la fase y la feature activa; sin el archivo o con formato raro no hay insignia ni error.
- Given que edito `PROJECT-STATE.md`, Then la insignia se actualiza en < 2 s.
- Given un repo con cambios, Then la barra muestra rama y recuentos y el árbol marca los archivos.
- Given una carpeta Windows sin `git`, Then «n/d».
**Cómo verificar:** tests del parser con ejemplos reales y malformados; capturas; manual con 2 proyectos `agf`.
**Notas de arquitectura:** §8.2 (integración `agf`, Git), S36, S39.
