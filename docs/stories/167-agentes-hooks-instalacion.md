# 167 — Instalar hooks de Codex y Gemini
**Objetivo:** Ampliar «Instalar hooks» (FR-87) para registrar los hooks de Codex y Gemini, con copia de seguridad, idempotencia y claves propias.
**Cubre:** FR-108 (S339) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-helper/src/settings.rs` (`install-hooks`, orden de claves, `.agm-bak`); `agm-core/src/helper_install.rs` (`install_hooks`, `hooks_argv`); story 166. Verificar la sintaxis real de Codex (`~/.codex/config.toml`, `notify`) y Gemini (`gemini hooks`, `~/.gemini/settings.json`) con las versiones instaladas.
**Dependencias:** 166. **Paralelizable con:** 162.
**Archivos a tocar:** `crates/agm-helper/src/settings.rs`, `crates/agm-core/src/helper_install.rs`.
**No tocar:** `agm-ui`; `claude.rs`; la instalación de hooks de Claude (comportamiento intacto).

**Supuestos**
- S339: por proveedor solo se añaden las entradas de AGCIA (`agm-helper hook --agent <id> …`), con copia `*.agm-bak` previa e idempotencia; si el archivo del proveedor no parsea o su formato no admite hooks, se omite con aviso y no se modifica.
- Un proveedor no instalado (`codex`/`gemini` ausentes) no genera error.

**Criterios de aceptación**
- Given `~/.codex` y `~/.gemini` de prueba (HOME temporal), Then «Instalar hooks» deja copias `.agm-bak`, añade solo claves propias y es idempotente (segunda ejecución sin cambios) (AC3).
- Given un archivo de proveedor ilegible, Then no se toca y el resultado informa del proveedor omitido.
- Given proveedores ausentes, Then el resultado lista «no instalado» sin error.
- Given la instalación de Claude, Then sigue idéntica (tests previos intactos).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
