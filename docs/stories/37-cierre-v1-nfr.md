# 37 — Cierre de v1: NFR y capturas
**Objetivo:** verificar los criterios de aceptación de v1 y cerrar NFR-1/4/6/8/9/10 con evidencia.
**Cubre:** NFR-1, 4, 6, 8, 9, 10; criterios PRD v1 (1)–(6).
**Dependencias:** 18–36 y 38 (y que la puerta estética esté aprobada). Hito v1-09.
**Alcance — incluye:**
- Repetir `startup.ps1`, `idle.ps1` (6 `claude`, 5 min, n = 3) y `ram.ps1` y compararlos con la línea base del MVP (NFR-10: NFR-1 y NFR-6 «Pasa»; RAM +≤ 10 MB).
- `scripts/check.sh` completo (incluye `agm-theme` y `no_literals`); `docs/v1-resultados.md` con cifras citadas de `bench/results`.
- Capturas de todas las pantallas (pestañas, paneles, árbol, visor, editor, paleta, panel global, bandeja, estados vacíos) revisadas por QA y por el usuario.
- Checklist manual del usuario (teclado real, notificaciones, `wsl --shutdown`, reinstalar el helper e `install-hooks` sobre su `settings.json` real con la copia `.bak`).
- Verificar que no se exige migrar el estado del usuario y que FR-14 queda fuera (v2).
**No incluye:** FR-14, FR-18.
**Criterios de aceptación**
- Given las mediciones, Then NFR-1/6 «Pasa», NFR-4 sin subir > 10 MB y cada cifra de `docs/v1-resultados.md` coincide con un JSON.
- Given `scripts/check.sh`, Then NFR-8 y NFR-9 pasan.
- Given el escenario PRD v1 (permiso → panel < 1 s → notificación → decisión según A2, `agf`, edición, deuda UX 4/4), Then cada punto tiene evidencia.
- Given las capturas, Then QA y usuario las aprueban con el criterio «limpio, elegante, software/IA/desarrollo».
**Cómo verificar:** harness `bench/`, `scripts/check.sh`, revisión de capturas.
**Notas de arquitectura:** §6 (NFR), §8.5 (R8, R12).

**Observaciones de QA 35 (docs/qa/35.md):** en Windows cada handle abierto sobre un directorio bloquea el rename de su padre: no añadir watches por directorio ni nuevos consumidores de `full` sin tope. Modo degradado (> 8000 dirs) no ve profundidad ≥ 2 y emite `full` cada ≤ 3 s; aviso solo en log (valorar marca discreta en UI). Con ráfaga sostenida, cada vuelta al recursivo hace un recorrido completo (O8). Rename inmediato tras `Cmd::New` puede dar Acceso denegado < 0,5 s (O9).
