# 35 — Vigilante del árbol Windows por directorio
**Objetivo:** bajar la CPU del árbol Windows en ráfagas sobre carpetas ignoradas.
**Cubre:** FR-19 (CPU del árbol); criterio PRD v1; backlog 13/15.
**Dependencias:** 12, 13. Hito v1-09; puede ir en paralelo con la 36 (máx. 2 a la vez).
**Alcance — incluye:**
- Sustituir el `notify` recursivo por vigilancia por directorio no ignorado (lista salida de `ignore`), movida a un módulo compartido (`agm-tree`) usado también por `agm-helper::watch`.
- Tope de 8000 directorios (por encima, sondeo del primer nivel con aviso); directorios nuevos añaden su vigilante; un cambio en `.gitignore` reconstruye el conjunto.
- `drain` sin reconstrucción por snapshot en cola (backlog 13).
- Casos en `tests/wsl_hostile.rs` solo si el helper cambia su entrada.
**No incluye:** vsync (36).
**Criterios de aceptación**
- Given una carpeta ignorada (`node_modules`, `target`) con ráfaga de miles de eventos, Then la CPU del proceso < 5 % de un núcleo (antes ~15-19 %) con el resultado en `bench/results`.
- Given crear/borrar un archivo en un directorio no ignorado, Then el árbol lo refleja en < 1 s.
- Given una carpeta nueva y un cambio en `.gitignore`, Then el vigilante se ajusta sin reiniciar.
- Given > 8000 directorios, Then aviso y sondeo del primer nivel.
**Cómo verificar:** benchmark de ráfaga antes/después (JSON); tests del módulo; `scripts/check.sh`.
**Notas de arquitectura:** §8.4 (vigilante del árbol).
