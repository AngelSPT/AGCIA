# 169 — Manual, checklist y estado de v1.9 (solo documental)
**Objetivo:** Prosa del manual de v1.9, checklist manual ampliado, capturas por tema y estado/README; sin mediciones.
**Cubre:** FR-113 (parte documental) · architecture §18.
**Referencias:** docs/prd.md §2j; docs/architecture.md §18; `docs/manual-usuario.md`; `docs/checklist-manual.md`; story 147 (modelo).
**Dependencias:** 148–168. **Paralelizable con:** 168 (solo toca `docs/`).
**Archivos a tocar:** `docs/manual-usuario.md`, `docs/checklist-manual.md`, `docs/stories/README.md`, capturas en `docs/qa/`.
**No tocar:** Código de producción; mediciones (170).

**Supuestos**
- Los atajos ya están en la guía (148); aquí solo la prosa de uso: historial, reanudar, contexto, plantillas, envío y cola, Codex/Gemini, buscar en el scrollback, tareas, plantillas de layout y pegado seguro.
- La checklist manual incluye: Ctrl+V en `vim`/`nano`, pegado multilínea, soltar rutas con el panel en una subcarpeta, reanudar desde el historial, cola tras reiniciar (en pausa), confianza de `tasks.toml` ajeno, hooks de Codex/Gemini con copia `.agm-bak`.

**Criterios de aceptación**
- Given el manual, Then cubre cada FR-104…112 con su atajo y el test de sincronía registro↔manual pasa.
- Given la checklist, Then contiene los casos manuales anteriores.
- Given el README de stories, Then 148–170 constan con su estado.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 157 H1): actualizar el PRD FR-112 AC1 («con bracketed no se confirma»): bajo tmux el flag no es fiable y se confirma siempre la multilínea (S336 en §18.5 ya actualizado).

> Nota del orquestador (QA 154 I1): añadir al checklist manual la prueba con ratón real de «Reanudar» y «Reintentar» en el selector de historial (el arnés no pudo validar clics dentro de la caja).
