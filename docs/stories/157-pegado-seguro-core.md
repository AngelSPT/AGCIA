# 157 — Pegado seguro y rutas relativas: política pura
**Objetivo:** Lógica pura de FR-112: cuándo confirmar un pegado multilínea, cuándo Ctrl+V va a la aplicación (`alternate_on`) y cómo relativizar rutas soltadas al cwd del panel; clave de configuración `paste_confirm`.
**Cubre:** FR-112 (S336, S337) · architecture §18.
**Referencias:** docs/architecture.md §18.1–18.2; `agm-core/src/{termpaste.rs (text_bytes, drop_paths, relativize),settings.rs (parse_config, Config)}`; `agm-ui/src/term_view/{paste.rs,input.rs}` (consumidores, no se tocan aquí).
**Dependencias:** —. **Paralelizable con:** 151.
**Archivos a tocar:** `crates/agm-core/src/{termpaste.rs,settings.rs,state.rs}` (campo `paste_confirm` en `Config`).
**No tocar:** `agm-ui`; Ctrl+V actual en `input.rs` (lo cambia la 158).

**Supuestos**
- S336: `needs_confirm(text, bracketed, enabled) -> Option<usize>` = `Some(líneas)` con ≥ 2 líneas, sin bracketed paste y `enabled`; `paste_confirm` por defecto `true`; valor inválido ⇒ aviso y `true`.
- `ctrl_v_action(alt: Option<bool>, clipboard_has_data) -> {Paste, SendCtrlV}`: con `alt = Some(true)` ⇒ `SendCtrlV`; `None` (desconocido) ⇒ comportamiento actual.
- S337: `drop_paths_cwd(cwd: Option<&str>, root, paths, absolute)`: relativa al cwd si está debajo; si `cwd` es `None` cae a la raíz (comportamiento actual); `./` si empieza por `-`; Mayús = absoluta.

**Criterios de aceptación**
- Given 5 líneas sin bracketed paste y `paste_confirm = true`, Then `needs_confirm = Some(5)`; con bracketed o desactivado, `None` (AC1).
- Given `src/a.rs` con cwd `/p/src`, Then `a.rs`; con cwd `/p/other`, ruta relativa al cwd o absoluta según esté debajo (AC3); nombres hostiles (`-x`, saltos de línea) siguen sin inyección (AC4).
- Given `alt = Some(true)`, Then Ctrl+V = `SendCtrlV`; con `Some(false)` o `None`, `Paste` como hoy (AC2).
- Given `config.toml` con `paste_confirm = "x"`, Then aviso y valor por defecto.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
