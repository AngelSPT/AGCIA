# 116 — Manual configuracion
**Objetivo:** Actualizar `docs/manual-usuario.md`: corregir `layout.json`→`state.json` y añadir la sección «Configuración» (ajustes, temas, zoom, atajos reasignables, helper, no molestar, filtro del árbol, nombres de pestañas), todo cubierto por los tests de sincronía.
**Cubre:** FR-91 (manual) · S222, S224.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 104, 105, 107, 109, 110, 112, 114, 115.
**Paralelizable con:** 111.
**Archivos a tocar:** `docs/manual-usuario.md`, `agm-ui/src/manual_view.rs` (solo tests nuevos).
**No tocar:** Código de producción.
**Alcance — incluye:**
- Corregir `layout.json` por `state.json`; sección «Configuración» con una subsección por función v1.7; filas de atajos nuevas (zoom, Ctrl+1…9, F2…) sincronizadas con el registro.
- Tests: el manual no contiene `layout.json`; cada atajo del registro está en el manual; encabezados esperados incluyen «Configuración»; las tablas se parsean con `agm-md` sin pánico.
**No incluye:** No incluye: capturas ni traducciones.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Desfase manual/registro (el test lo detecta).
2. Texto de una función aún no integrada: solo documentar lo ya fusionado.

**Criterios de aceptación**
- Given el manual, Then no contiene `layout.json` y tiene la sección «Configuración» (FR-91 AC4).
- Given el registro, Then todo atajo está en el manual (test existente).
- Given el manual renderizado (109), Then la sección nueva se ve correctamente en los 3 temas.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Tests de manual; revisión visual. QA FOCALIZADO ≤ 30 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-91 (manual).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
