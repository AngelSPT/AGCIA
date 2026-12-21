# 172 — Verificar el destino de prompts y tareas

Revalidar agente, conversación, panel, proceso y cwd justo antes de escribir. Ante ambigüedad bloquear y conservar el texto. Gemini sin asociación verificable no se envía. Las tareas solo van a shell compatible o shell nuevo elegido.

[PRD §2l](../prd.md) · FR-117 · [Arquitectura §19.3](../architecture.md) · Dependencias 148, 151, 161, 164

**Código** · `crates/agm-ui/src/tabs/queue_glue.rs` selección y despacho, `crates/agm-core/src/panel.rs` identidad, flujo de tareas en UI.

## Criterios de aceptación

- Si el destino caduca, se bloquea el envío antes de escribir y queda texto recuperable con un aviso.
- Una tarea dirigida a un agente, a un programa en primer plano o a una carpeta incorrecta se bloquea. Se ofrece un shell nuevo.

**Prueba focalizada** · Pruebas con dos sesiones, cwd cambiado, proceso terminado y Gemini sin PID desde Bash. Afirmar cero bytes ante bloqueo. Verificar shell seleccionado y creación explícita en cwd esperado.
