# 47 — Árbol: operaciones de archivo en la UI (S72, S75, S76)
**Objetivo:** exponer en el árbol las operaciones de la 46: atajos, menú contextual, nombres, confirmaciones y arrastrar y soltar interno.
**Cubre:** FR-35, NFR-6, NFR-8, NFR-9; S72, S73, S75, S76.
**Dependencias:** 46, 39.
**Alcance — incluye:**
- Atajos Ctrl+C/X/V, Supr, F2 resueltos en `TreeView::on_key_down` solo con `focus.is_focused` y sin entrada de nombre activa (`tree_key_action(key, mods, tree_focused, editing) -> Option<Op>`, pura y con test).
- Menú contextual (clic derecho; overlay propio, `ModalGuard`, Esc/clic fuera): Copiar, Cortar, Pegar, Renombrar, Eliminar, Nuevo archivo, Nueva carpeta; `NameInput` en la fila con validación de nombre y hermanos.
- Portapapeles interno de la sesión (la integración con Windows va en 48); eliminar y reemplazar con `dialog.rs`; cola FIFO con progreso «Copiando n/total · Cancelar» solo por eventos.
- Refresco: tras la operación se espera el listado y se selecciona la fila nueva (`pending_select`, tope 3 s); el modelo no se muta a mano.
- DnD interno: mover (Ctrl = copiar). Sincronía con visor/editor: renombrar/mover actualiza la ruta; borrar cierra si está limpio y, con cambios sin guardar, avisa y lo marca «sin archivo».
**No incluye:** portapapeles de Windows, drop desde el Explorador y arrastre hacia fuera (48–49), multiselección si el árbol no la tiene.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Los atajos NUNCA actúan con el foco en el terminal, el editor o el visor (prueba real con `AGM_TEST_SCRIPT`).
2. Nombres inválidos/duplicados se validan antes de enviar; mayúsculas insensibles en Windows.
3. Sin pérdida de texto en el editor al renombrar/mover/borrar.
4. Sin temporizadores en reposo; `TreeView` y overlays en módulos propios (R14); tokens/contraste NFR-8/9.

**Criterios de aceptación**
- Given foco en el árbol, Then Ctrl+C/X/V, Supr y F2 actúan; con foco en el terminal o el editor la tecla les llega a ellos.
- Given eliminar, Then siempre pide confirmación (papelera en Windows, borrado definitivo avisado en WSL); pegar sobre un nombre existente crea «copia»; mover sobre uno existente pide confirmar el reemplazo.
- Given crear/renombrar/pegar, Then la fila aparece en su sitio (orden FR-33) y queda seleccionada.
- Given un documento abierto y modificado y lo renombro/borro, Then no se pierde texto.
- Given `bench/startup.ps1`, `--bench latency` (n ≥ 200) e `idle.ps1` (6 `claude`, 5 min, n = 3), Then NFR-1 < 300 ms, NFR-2 app p50 < 10 ms (holgura ≥ 1 ms) y NFR-6 < 1 %, sin empeorar más de 5 ms, 1 ms y 0,1 puntos respecto a master (cifras antes/después citadas; binarios base/nuevo alternados, ventana activa).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh` (`C:\Users\angel\dev\<tuya>` con su `target\`), ejecutables copiados, capturas/logs/JSON sueltos en `C:\Users\angel\dev\` y `%TEMP%\agm-*`; lo que deba conservarse se trae antes a `docs/qa`/`bench/results`; tras fusionar se borra el `target/` del worktree WSL (CLAUDE.md, regla del usuario 2026-11-23). Una sola copia de compilación de Windows viva por subagente.
**Cómo verificar:** `scripts/check.sh`; checklist manual (WSL y Windows) con capturas en `docs/qa/47/`; arranque/latencia/idle antes y después. QA valida contra FR-35 y §9.7.
**Notas de arquitectura:** §9.7; R14.

## 🔗 Relacionado
[[46-fsops-helper-y-local]] · [[48-portapapeles-windows-y-drop-externo]] · `docs/prd.md` FR-35, S75, S76
