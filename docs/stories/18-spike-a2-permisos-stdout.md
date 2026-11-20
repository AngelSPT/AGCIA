# 18 — Spike A2: ¿acepta `claude` la decisión de permiso por stdout del hook?
**Objetivo:** verificar con `claude` 2.1.327 si el hook `PermissionRequest` acepta una decisión allow/deny impresa por stdout, y dejar documentado el veredicto y el plan B antes de FR-13.
**Cubre:** PRD v1 criterio (1); decisión abierta A2/A8; riesgo R7.
**Dependencias:** — (hito v1-01; puede ir en paralelo con la 19).
**Alcance — incluye:**
- Script de spike en `spike/a2/` (no en `crates/`) con un hook mínimo que imprime `hookSpecificOutput.decision.behavior = allow` y otro con `deny`; se prueba sobre una configuración de usuario de PRUEBA (`HOME`/`CLAUDE_CONFIG_DIR` temporal), nunca sobre `~/.claude/settings.json` real.
- Probar los casos: allow, deny, sin salida con timeout (Claude muestra su prompt), salida mal formada, herramienta de solo lectura vs. escritura.
- Probar el plan B1: hook `PreToolUse` con `permissionDecision: allow|deny|ask`; anotar qué permisos NO cubre.
- `docs/spike-a2.md` con: versión de `claude` y fecha, muestras reales del JSON de entrada del hook (`PermissionRequest`, `PreToolUse`) para el test de contrato, veredicto (Sí / No / formato inestable) y plan elegido (completo, B1 o B2 notificación + «ir al terminal», architecture §8.2).
- Se usa el `claude` interactivo oficial sobre tmux; prohibido `claude -p` y Agent SDK (PRD §6).
**No incluye:** código en `crates/`, instalación de hooks reales (story 26), bandeja (story 30).
**Criterios de aceptación**
- Given `claude` 2.1.327 con el hook de spike, When llega un permiso y el hook imprime allow, Then el documento registra si la herramienta se ejecutó sin prompt (con captura del terminal o transcripción) y lo mismo para deny.
- Given el hook sin salida y con timeout, Then queda documentado que Claude muestra su prompt normal.
- Given el resultado, Then `docs/spike-a2.md` declara el veredicto de A2 y el plan (A8 cerrada) y las muestras JSON reales quedan guardadas como fixtures en `spike/a2/`.
- Given el árbol de trabajo, Then `~/.claude/settings.json` real tiene el mismo hash antes y después del spike.
**Cómo verificar:** revisar `docs/spike-a2.md` y los fixtures; comparar el hash de `~/.claude/settings.json`; repetir una prueba allow y una deny con el script.
**Notas de arquitectura:** §8.2 (veredicto A2, B1/B2), §8.5 (R7, A8). El veredicto solo condiciona la story 30; el resto de v1 no depende de él.
