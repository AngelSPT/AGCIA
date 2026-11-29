# 89 — Terminal: línea formada en caché, `build_row` lineal y barra sin parpadeo
**Objetivo:** Que las filas limpias no vuelvan a formarse cada frame, que `build_row` sea lineal y que la barra de desplazamiento no parpadee con salida continua.
**Cubre:** FR-73 (P3, P4, P6) · S256.
**Referencias:** architecture §14.2 (FR-73); S256; R61.
**Dependencias:** 86, 87
**Paralelizable con:** 90 (ola 4; zonas disjuntas: `term_view/{paint,rows}` frente a `agm-core/{tree,helper_client}`).
**Archivos a tocar (89):** `crates/agm-ui/src/term_view/{paint,rows,mod}.rs`, `crates/agm-ui/src/scrollbar.rs` y la lógica de estado de la barra del terminal (`agm-core::tmuxscroll`/`term_view`).
**No tocar:** `conpty.rs`, `term.rs`, `input.rs` (91).
**Alcance — incluye:**
- `RowData.lines: Option<Vec<ShapedRun>>` (línea formada + x) con clave `shape_key=(tamaño de fuente, escala, generación de tema)` en `RowCache`; una fila limpia reutiliza la línea: sin `shape_line`, sin `font_base.clone()` ni `String` por tramo y frame. El plan «qué filas formar» es una función pura (`plan_shape`) con contador de peticiones, para probarla sin GPUI.
- `Run.end_col` mantenido al añadir texto; `build_row` compara `end_col == col` (lineal, P4).
- Barra (D1 de v1.3): no pasa a `Full` por historial nuevo estando al fondo (solo por gesto, hover o arrastre) y el fundido de salida no se reinicia con cada consulta (histéresis 1 s); sin consultas nuevas a tmux.
**No incluye:** `scrolling_history`, troceo de `advance` (91).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Invalidación de la caché: tema, zoom/tamaño de fuente, DPI, selección, resize y modo copia (R61): cada eje con prueba.
2. Memoria: `ShapedLine` retiene el layout; la caché se descarta con el resize y no crece por encima de filas×runs.
3. La barra debe seguir apareciendo al desplazar con rueda/arrastre y en modo copia.

**Criterios de aceptación**
- Given 2 frames seguidos con 0 filas sucias, Then `plan_shape` devuelve 0 y no hay llamadas a `shape_line` (FR-73 AC1).
- Given una fila de 500 columnas con 500 runs, Then `build_row` tarda < 1 ms (FR-73 AC2; microprueba).
- Given cambio de tema, de tamaño de fuente o de escala, Then todas las filas se vuelven a formar una vez (test por eje).
- Given 6 terminales con salida continua, Then la barra no parpadea (captura/serie de capturas de QA) (FR-73 AC3; la cifra de CPU la mide la 97).
- Given `scripts/check.sh`, Then sale 0 (fmt, clippy `-D warnings`, tests de todos los crates incl. `agm-ui`/`agm-app`, `cargo deny`, `no_literals`, contraste, build release; desde la 84). NUNCA `cargo fmt` fuera de la 84.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias de `plan_shape`, `build_row` e invalidación; capturas del arnés en Windows real. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 97). QA valida contra PRD §2g y architecture §14.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §14.2 FR-73, S256, R61.

## 🔗 Relacionado
[[86-dividir-term-view]] · [[91-terminal-io-robusto]] · [[97-cierre-v1-6-nfr]] · `docs/prd.md` §2g · `docs/architecture.md` §14
