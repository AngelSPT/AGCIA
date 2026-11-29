# 102 — Agm md render
**Objetivo:** Componente GPUI `md_view` que pinta un `Doc` con tokens del tema (sin literales), virtualizado, con tablas alineadas, código resaltado, enlaces y API reutilizable para v1.8.
**Cubre:** FR-92 (b) · S223, S279, S280.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 99, 101.
**Paralelizable con:** 100.
**Archivos a tocar:** `crates/agm-ui/src/md_view/{mod,layout,blocks,table,code,links}.rs`, `agm-ui/src/lib.rs` (solo `mod`), `agm-ui/Cargo.toml` (dep `agm-md`).
**No tocar:** `manual_view.rs` (109), `code_view` (salvo exponer el resaltado si hiciera falta, mínimo), `agm-md`.
**Alcance — incluye:**
- API: `MdView::new(Arc<str>, MdContext{base_dir, on_link, on_copy})` y `set_source`; hereda `cx.theme()` y se repinta con `refresh_windows` (sin suscripción propia).
- Bloques: h1–h6 con escala del tema, párrafos con ajuste, listas anidadas/tareas, citas, reglas, código en línea, énfasis/negrita/tachado, imágenes locales acotadas.
- Tablas: ancho de columna medido (tope por columna), alineación de `aligns`, scroll horizontal propio.
- Código: resaltado de `agm-core::viewer` mapeado a `theme.syntax` + botón copiar; enlaces: `#ancla` salta al encabezado, relativo/`file:` abre (FR-67), `http(s)` (FR-69), otro esquema = nada.
- Virtualización por bloques con altura cacheada por `(ancho, generación de tema, fuente)` y corrección de desplazamiento (R80).
**No incluye:** No incluye: TOC/búsqueda (109), vista previa del editor (v1.8), edición.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Scroll/anclas inexactos con alturas estimadas (R80).
2. Cero wakeups en reposo: sin temporizadores ni animaciones.
3. Enlaces: validar esquema y no abrir rutas fuera de lo permitido por FR-67/69.

**Criterios de aceptación**
- Given 5 000 líneas de Markdown, Then primer frame < 50 ms y 0 wakeups en reposo (AC4; medición ligera aquí, formal en 117).
- Given tabla `:--|:-:|--:`, Then columnas alineadas (captura) y desbordamiento con scroll horizontal.
- Given ```` ```rust ````, Then colores solo de tema (`no_literals`) y botón copiar copia el texto exacto.
- Given `[x](#ancla)`, Then salta; `[x](./a.md)` abre; `javascript:`/`file://` fuera de alcance no hace nada (AC5).
- Given cambio de tema, Then el documento se repinta con los colores nuevos.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias del diseño de alturas/virtualización (puras) y de resolución de enlaces; manual en Windows. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-92 (b).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
