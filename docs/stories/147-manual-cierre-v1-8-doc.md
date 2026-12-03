# 147 — Manual y cierre documental de v1.8
**Objetivo:** Documentar v1.8 en el manual, ampliar el checklist manual y cerrar la versión SOLO en documentos; sin mediciones de rendimiento.
**Cubre:** FR-103 (S236, S321) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (j); `docs/manual-usuario.md`, `docs/checklist-manual.md`, `docs/stories/README.md`; patrón de la 116 (sin la parte de bench de la 117).
**Dependencias:** 126–146. **Paralelizable con:** 146 (solo toca `docs/`).
**Archivos a tocar:** `docs/manual-usuario.md`, `docs/checklist-manual.md`, `docs/stories/README.md`, `docs/qa/147.md`, capturas en `docs/qa/` (por tema).
**No tocar:** Código de producción; `bench/` (no se mide); la guía de atajos (ya hecha en la 126).

**Supuestos**
- S321: las mediciones de v1.8 se difieren al cierre conjunto v1.7→v1.9 (orden del usuario 2026-12-01).
- Los AC de rendimiento de FR-95…101 (< 100 ms búsqueda, < 16 ms tecla, 0 wakeups, RAM) quedan listados como pendientes de medir en el cierre de v1.9.

**Criterios de aceptación**
- Given el manual, Then describe buscar/reemplazar, ir a línea, búsqueda global, pestañas, diff, vista previa, edición asistida, multicursor y barra horizontal; el test de sincronía registro↔manual pasa.
- Given el checklist manual, Then incluye los casos de v1.8 (WSL sin `rg`, helper antiguo, repo sin git, CRLF, 3 temas).
- Given capturas por tema (Oscuro, Claro, VS Code) de banda de búsqueda, marcas de diff y vista previa, Then están en `docs/qa/`.
- Given el README de stories y PROJECT-STATE, Then reflejan v1.8 cerrada y las mediciones diferidas a v1.9.
- No se ejecuta ningún bench.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i

> Nota del orquestador (QA 144): documentar en el manual que en el editor de un `.md` Ctrl+Shift+V alterna la vista previa (no pega; Ctrl+V sí pega), que el botón «Vista previa» se oculta con el visor < 520 px y que los enlaces de la vista previa no salen de la carpeta del archivo.
