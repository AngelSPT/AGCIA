# 56 — Maximizar terminal y navegar entre terminales
**Objetivo:** Zoom propio de la UI para el panel activo y atajos siguiente/anterior.
**Cubre:** FR-36.
**Dependencias:** 51 (estilo de botón), 52 (misma zona de tabs.rs).
**Paralelizable con:** 55 (cadena X).
**Archivos a tocar:** `crates/agm-ui/src/{panes,term_list,tabs}.rs`, `crates/agm-core/src/{layout,state}.rs`
**Alcance — incluye:**
- `TabPanes.maximized: Option<PaneId>`; `render_panes` pinta solo esa hoja; el `Layout` no cambia.
- `LayoutState.maximized` aditivo (`serde(default, skip_serializing_if)`), sin subir `SCHEMA_VERSION`; id inválido se ignora.
- Botón en `pane_header` + indicador «maximizado (n de m)»; atajos (`Ctrl+Shift+M`, `Ctrl+Shift+RePág/AvPág`, verificar libres); clic en `term_list` mantiene el maximizado.
- Coherencia al cerrar/crear con uno maximizado.
**No incluye:** `resize-pane -Z` (cada panel es su propia sesión tmux, §10.2).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Una sola resize ConPTY por transición; fuga al maximizar 50 veces (la mide la 66) — R23, Windows real.
2. Conflictos con atajos de readline/tmux.

**Criterios de aceptación**
- Given 3 paneles, Then maximizar el 2.º lo deja ocupando todo el área y restaurar devuelve exactamente las proporciones previas (test de layout).
- Given siguiente/anterior, Then cicla con vuelta por todos los terminales y enfoca el elegido; con uno maximizado, el nuevo activo pasa a ser el maximizado.
- Given cerrar/crear con uno maximizado, Then no hay paneles ocultos inalcanzables y la lista refleja todos.
- Given maximizar/restaurar, Then las sesiones tmux y sus PID no cambian; `layout.json` v1.1 sin el campo carga bien y con él restaura.
- Given el indicador, Then muestra «n de m».
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste de `agm-theme` (NFR-8) si se añaden tokens.
- Given que termina cada prueba/compilación en Windows, Then se borran la copia de `scripts/sync-win.sh`, sus `target\`, ejecutables, capturas/logs sueltos y `%TEMP%\agm-*` (CLAUDE.md); tras fusionar se borra el `target/` del worktree WSL.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas. QA FOCALIZADO (S84): diff + tests de los crates tocados + solo los criterios de riesgo no verificados por Dev; SIN mediciones NFR ni repetir el e2e del Dev (las mide la story 66). QA valida contra el PRD §2c y architecture §10, no solo que funcione.
**Notas de arquitectura:** §10.2 (S96), R23.

## 🔗 Relacionado
[[41-terminales-lista-y-mas]] · `docs/prd.md` §2c · `docs/architecture.md` §10

## Añadido por el orquestador (QA 57 D2/D3, docs/qa/57.md)
- D2: con la ventana muy estrecha el árbol (hasta 50 %) aplasta visor y terminal por debajo de 240/320 y deja botones recortados. Acotar el árbol a min(50 %, ventana − mínimos de visor/terminal − SEP) con suelo 160 y/o tamaño mínimo de ventana (~640×400). Criterio: a 640 px de ancho «Abrir Claude aquí», «+» y «×» del visor siguen visibles.
- D3: con el foco en el terminal, Ctrl+Alt+←/→ llega a bash como «^VC». Investigar la codificación de Ctrl+Alt+flecha en term_view (xterm: CSI 1;7C/D) y corregir si es de AGCIA.
