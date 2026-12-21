
## Cierre de historias

Aplica la sección «Commit local obligatorio por historia» de `AGENTS.md`
después de la aprobación de QA y antes de comenzar otra historia.

## Limpieza de residuos (OBLIGATORIO, regla del usuario 2026-11-23)
- Al terminar CADA prueba/compilación en Windows, borra lo que generaste:
  la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>`, incluido su
  `target\`), ejecutables copiados, capturas/logs/JSON sueltos en
  `C:\Users\angel\dev\` y temporales de tests (`%TEMP%\agm-*`). Los resultados
  que deban conservarse se traen antes al repo (`bench/results`, `docs/qa`).
- Al terminar una story (fusionada), borra el `target/` de su worktree en WSL.
- Nunca dejes más de una copia de compilación de Windows viva por subagente.
  Un `target\` de este workspace pesa varios GB: dejarlos llenó 200 GB del disco.
