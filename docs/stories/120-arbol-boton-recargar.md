# 120 — Árbol: mini botón «Recargar» (como el de VS Code)
**Objetivo:** Un botón pequeño con icono de refresco en la cabecera del árbol (fila del nombre del proyecto, a la derecha, junto al estado) que vuelve a listar el árbol completo desde disco, más un atajo (F5 con el foco en el árbol, reasignable si ya existe el registro de atajos) y la entrada «Recargar» en el menú contextual del vacío.
**Origen:** petición del usuario 2026-11-30 (tras la incidencia de 119: el árbol no reflejaba lo esperado).
**Referencias:** `crates/agm-ui/src/tree_view.rs` (cabecera ~l.1070, `drain`/`TreeMsg::Snapshot`), `crates/agm-core/src/tree.rs` (hilo del árbol, cliente helper/listado local), `crates/agm-core/src/shortcuts.rs`, `tree_view/menu.rs`.
**Dependencias:** sobre la rama de la 119 (mismos archivos). **Paralelizable con:** —.
**No tocar:** `agm-proto` (se reutiliza `ListTreeReq`; sin cambio de protocolo), `term_view`.

**Supuestos**
- S297: recargar = relistado completo (como al abrir el panel) conservando carpetas expandidas, selección (las rutas que sigan existiendo) y scroll; invalida la caché de reglas de ignore (`Filter`) y rearma el watcher si estaba caído (p. ej. helper reconectado). No muestra ignorados (eso es 113/114).
- S298: el icono usa solo tokens del tema activo (hover/pressed como el resto de botones de icono), tooltip «Recargar árbol (F5)», textos NFR-9. Mientras recarga, el icono se atenúa/gira y un segundo clic no lanza otro listado (se ignora o se encola uno). Sin coste en reposo.
- S299: si el helper no responde, aviso por el mecanismo `notice` existente; la UI no se bloquea.

**Criterios de aceptación**
- Given el árbol abierto, Then se ve el botón de recargar en la cabecera con tooltip.
- Given un archivo creado desde fuera sin que el watcher lo notifique (o watcher caído), When pulso el botón o F5 con el foco en el árbol, Then aparece en el árbol.
- Given carpetas expandidas y un archivo seleccionado, When recargo, Then siguen expandidas, la selección se conserva y el scroll no salta.
- Given recarga en curso, When pulso otra vez, Then no hay dos listados simultáneos.
- Given helper caído en proyecto WSL, Then aviso sin congelar la UI.
- Funciona en proyecto Windows y WSL; se ve bien en los temas existentes. `scripts/check.sh` verde.
