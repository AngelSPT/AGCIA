# 103 — Config validada
**Objetivo:** Núcleo de configuración: `config.toml` ampliado, validado campo a campo con avisos y guardado que conserva claves desconocidas y comentarios.
**Cubre:** FR-83 (núcleo) · S215, S284, S285.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** —.
**Paralelizable con:** 106.
**Archivos a tocar:** `crates/agm-core/src/{state.rs,settings.rs,lib.rs}`, `agm-core/Cargo.toml` (`toml_edit`), `agm-app/src/main.rs` (cargar, aviso único, `set_active` antes de abrir ventana).
**No tocar:** Vistas de UI (104), `agm-theme`.
**Alcance — incluye:**
- `Config` + `theme`, `font_px`, `dnd`, `hide_ignored`, `hidden_patterns`, `[keys]`; `load_config_checked(dir) -> (Config, Vec<ConfigIssue{key,reason}>)` (tipo, rango 8–32, tema desconocido→Oscuro, glob inválido, atajo no parseable); sintaxis rota → defecto + aviso con línea.
- `save_setting(dir, key, value)` con `toml_edit` sobre el texto re-leído, escritura atómica por el escritor coalescente (93), comprobación de mtime (R83).
- Aviso único al arrancar: toast + línea en `agm.log` con campo y motivo; `load_config` antiguo delega.
- `main` aplica `set_active(theme)` antes de crear la ventana (sin parpadeo, S213).
**No incluye:** No incluye: la vista Ajustes (104), zoom (105), reasignación (107).

**Riesgos técnicos que Dev y QA deben cubrir**
1. Pérdida de edición manual simultánea (R83).
2. `toml_edit` y `cargo deny` (R79).
3. Compatibilidad: un `config.toml` v1.6 sigue cargando idéntico.

**Criterios de aceptación**
- Given `theme = "x"`, Then Oscuro y aviso con el campo (FR-83 AC2).
- Given `font_px = 99`, Then se rechaza ese campo y los demás se aplican con aviso.
- Given `= roto [[`, Then valores por defecto + aviso con línea; sin pánico.
- Given guardar `theme` en un archivo con comentarios y `desconocida = 3`, Then ambos se conservan (AC4).
- Given dos guardados seguidos, Then gana el último y el archivo nunca queda a medias.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Tabla de casos de `load_config_checked` y de guardado en `agm-core` (tmpdir). QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-83 (núcleo).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
