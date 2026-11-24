# 57 — Divisores árbol↔principal y visor↔terminal
**Objetivo:** Divisor arrastrable con ratón y teclado, con persistencia, para el árbol y para visor↔terminal.
**Cubre:** FR-43 (a, c).
**Dependencias:** 55 (zona del visor), 56 si ya fusionada (body de tabs.rs).
**Paralelizable con:** 58 solo después; con cadena Y sí.
**Archivos a tocar:** `crates/agm-ui/src/{divider(nuevo),tabs,tree_view}.rs`, `crates/agm-core/src/state.rs`
**Alcance — incluye:**
- `agm-ui/src/divider.rs` (generaliza el patrón de `panes.rs:208-232`) con funciones puras `clamp_ratio`/`step_key` y tests.
- Árbol: ancho px (mín. 160, máx. 50 % de la ventana, doble clic = `t.widths.tree`); `State.tree_w` aditivo, global por ventana (S93).
- Visor↔terminal: proporción por pestaña (`Tab.split` aditivo), mínimos 240/320 px (S90), doble clic = proporción por defecto.
- Teclado: `Ctrl+Alt+←/→` con foco fuera del terminal; cursor `col_resize`; recorte con elipsis del árbol.
**No incluye:** wrap (58).

**Riesgos técnicos que Dev y QA deben cubrir**
1. `tabs.rs:2161` concentra la composición: coordinar con 56 (R27).
2. Acotar al cargar y al reducir la ventana; hit-test de `window_frame` intacto.

**Criterios de aceptación**
- Given arrastrar el divisor del visor, Then ambos lados cambian en vivo, respetan mínimos y tras reiniciar la proporción se conserva.
- Given arrastrar el del árbol, Then respeta 160 px/50 %, recorta con elipsis sin scroll horizontal y doble clic restablece el ancho; tras reiniciar se conserva.
- Given estado v1.1 sin los campos, Then carga con valores por defecto.
- Given el teclado, Then `Ctrl+Alt+←/→` mueve el divisor solo con el foco fuera del terminal.
- Given la barra de título, Then su hit-test no regresiona.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.3 (S99), R27.

## 🔗 Relacionado
[[38-barra-titulo-propia]] · `docs/prd.md` §2c · `docs/architecture.md` §10

## Añadido por el orquestador (QA 55 D2)
- Con el editor estrecho (~480 px, que el divisor ahora permite) y el archivo modificado, la cabecera del visor no cabe: «Solo lectura» se corta y «×» queda inalcanzable. Criterio: al ancho mínimo del editor (240 px, S90) el botón «×» y Guardar siguen visibles y clicables (abreviar «● modificado» a «●», ocultar/compactar «Solo lectura» o recortar la ruta primero).
