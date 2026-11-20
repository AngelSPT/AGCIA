# 25 — Rediseño de árbol, visor y paleta
**Objetivo:** aplicar el sistema visual a las pantallas de exploración con iconografía por tipo y selección clara.
**Cubre:** FR-23, NFR-8, NFR-9.
**Dependencias:** 22, 23 (tokens, fuentes, marco), 20. Hito v1-03; puede ir en paralelo con la 26.
**Alcance — incluye:**
- Árbol: iconografía por tipo (glifos de la Nerd Font o fallback), sangría con guías finas, selección y hover con tokens, estados vacíos ya de la 24.
- Visor: cabecera con ruta, tipografía `mono`, números de línea, tema `syntect` de la 22, aviso de truncado estilizado.
- Paleta (Ctrl+Shift+P / Ctrl+P fuera del terminal): overlay con elevación, lista con acento solo en selección, resultado vacío con mensaje.
- Cero literales (`no_literals` bloqueante) y capturas antes/después.
**No incluye:** marcas de git en el árbol (32, tras la 27); edición (34).
**Criterios de aceptación**
- Given un repo con `.rs`, `.py`, `.xml`, `.md`, Then cada tipo muestra su icono y el árbol conserva respeto de `.gitignore` y refresco < 1 s.
- Given las capturas de árbol, visor y paleta, Then todo texto/foco pasa NFR-8 y `no_literals` pasa.
- Given la apertura de 1 MB en el visor, Then sigue < 100 ms (sin regresión de la story 14).
- Given `idle.ps1`, Then NFR-6 < 1 %.
**Cómo verificar:** `scripts/check.sh`; capturas revisadas por QA y por el usuario («limpio, elegante»); test de carga de 1 MB.
**Notas de arquitectura:** §8.1; paleta y fuzzy según la 20.
