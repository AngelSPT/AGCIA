# 49 — Spike (opcional): arrastrar del árbol hacia el Explorador (S79, R18)
**Objetivo:** averiguar si `DoDragDrop` con un `IDataObject` propio (`HDROP`) es viable sin reentrar en el bucle de GPUI; puede cerrarse como «no viable».
**Cubre:** FR-35 (arrastre hacia fuera), R18; S79.
**Dependencias:** 48. Opcional: solo si el usuario lo pide tras ver la 48; no bloquea la 50.
**Alcance — incluye:**
- Prototipo acotado: lanzar `DoDragDrop` tras el manejador (mensaje en cola a la subclase de la ventana, como `SC_KEYMENU`) con `IDataObject` `HDROP`; probar WSL (`\\wsl.localhost`) y Windows, soltar en el Explorador.
- Informe en `docs/spikes/49-arrastre-hacia-explorador.md` con decisión: integrar (en la misma story, si cabe) o cerrar documentando que el camino es Copiar ⇒ Pegar.
**No incluye:** integración definitiva si exige parchear el vendor de forma inestable; cualquier cambio de comportamiento del drop hacia dentro.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Reentrada del bucle modal de OLE en GPUI (R18): sin bloqueos, sin eventos perdidos, sin fugas de COM.
2. Cancelar el arrastre (Esc) y soltar en destino no válido no hacen nada.
3. Timebox: 1 sesión; si hay inestabilidad se cierra como «no viable».

**Criterios de aceptación**
- Given el prototipo, Then se documenta con evidencia (capturas y hashes) si soltar en el Explorador copia sin colgar ni regresar NFR-2/NFR-5.
- Given que no es viable, Then queda escrito el motivo y S79 se actualiza («solo Ctrl+C ⇒ pegar»).
- Given que se integra, Then la copia resultante tiene hash idéntico y el árbol sigue respondiendo durante el arrastre.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** revisión del informe y prueba manual; si se integra, `scripts/check.sh` y latencia antes/después. QA valida contra S79 y R18.
**Notas de arquitectura:** §9.7 (c); R18.

## 🔗 Relacionado
[[48-portapapeles-windows-y-drop-externo]] · [[50-cierre-v1-1-nfr]] · `docs/prd.md` FR-35, S79
