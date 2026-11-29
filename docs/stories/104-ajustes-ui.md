# 104 — Ajustes ui
**Objetivo:** Vista «Ajustes» (Archivo → Ajustes y paleta): formulario sobre `config.toml` con aplicación inmediata; incluye el selector de tema.
**Cubre:** FR-83 (UI) · S215, S274.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 100, 103.
**Paralelizable con:** 105.
**Archivos a tocar:** `crates/agm-ui/src/settings_view/{mod,model,widgets}.rs`, `agm-ui/src/tabs/menus.rs` (entrada), `tabs/usage_manual.rs`-estilo para vista única, `agm-core/src/file_menu.rs` (comando).
**No tocar:** `agm-theme` (salvo token de foco si falta), `shortcuts` (la reasignación va en la 107), árbol/zoom (campos se añaden en 105/114).
**Alcance — incluye:**
- Campos: cwd/cmd/socket/session/distro/wrap (los 6 de hoy) + tema (3 opciones con muestra) + «No molestar»; cada cambio = `save_setting` + aplicación inmediata (`set_theme`, etc.).
- Navegación por teclado completa, foco visible, NFR-8; textos y medidas solo por tokens.
- Muestra de aviso de config inválida en la vista (campo y motivo) además del toast.
- Vista única como Manual/Uso (reusa su patrón de pestaña).
**No incluye:** No incluye: zoom (105), atajos (107), patrones del árbol (114).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Re-render sin crear temporizadores (AC4 FR-81).
2. Cambiar de tema con 3 pestañas y 6 terminales < 200 ms (R86): medir aquí de forma ligera.
3. Valores inválidos tecleados no deben corromper el archivo.

**Criterios de aceptación**
- Given Ajustes, When elijo «Claro», Then toda la ventana, terminales y editor cambian sin perder sesiones y tras reiniciar sigue Claro (FR-81 AC1/2, FR-83 AC1).
- Given cada ajuste, Then se aplica sin reiniciar y sobrevive al reinicio.
- Given `config.toml` con un valor inválido, Then Ajustes lo muestra con su motivo.
- Given solo teclado, Then todos los campos son alcanzables y operables (AC3).
- Given capturas de Ajustes en los 3 temas, Then sin texto ilegible.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias del modelo `Settings`; manual en Windows. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-83 (UI).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
