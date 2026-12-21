# 183 — Pegado de terminal en agentes

[FR-123, S351](../prd.md) · [Arquitectura §19.7](../architecture.md)

- En Codex, Claude, Antigravity y OpenCode, `Ctrl+V` pega igual que `Ctrl+Shift+V`, incluso en pantalla alterna o si se arrancó el agente desde Bash. Con el portapapeles vacío avisa y evita enviar la tecla al agente.
- Mantener la prioridad de archivos, texto e imágenes, la confirmación de varias líneas y el pegado sin Intro. Vim, Nano y los demás programas de pantalla alterna reciben la tecla original.
- Consultar el programa activo por sesión al pulsar el atajo. Verificar la consulta con tmux real, un helper antiguo y pruebas de enrutamiento. No registrar contenidos del portapapeles.
