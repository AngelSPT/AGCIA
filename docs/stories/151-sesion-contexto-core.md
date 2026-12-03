# 151 — Contexto de sesión en el modelo del panel
**Objetivo:** Extender `SessionBook` con `ctx_tokens`/`ctx_window` por sesión y pedir el dato al helper por eventos (`Stop`, `SessionStart`, Panel visible), sin sondeo.
**Cubre:** FR-104 (S326) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-core/src/panel.rs` (`Session`, `SessionView`, `apply_hook`, `take_changed`, `Snapshot`); `panel_driver.rs`; `helper_client.rs`; `claude.rs` (`Input.transcript_path`); story 149.
**Dependencias:** 149. **Paralelizable con:** 157.
**Archivos a tocar:** `crates/agm-core/src/{panel.rs,panel_driver.rs,helper_client.rs}`.
**No tocar:** `claude.rs` (adaptador, sin cambios); `agm-ui`; protocolo (149).

**Supuestos**
- S326: ventana 200 000 salvo `[1m]` en el nombre de modelo; sin ventana ⇒ solo tokens; **coste = «n/d»** (no existe en transcripts ni hooks y no se inventa una tabla de precios).
- La petición `ctx` se coalesce: como mucho una en vuelo por helper; no hay temporizador; se emite en `Stop`, `SessionStart` y al pasar el Panel a visible. Helper sin feature `transcripts` ⇒ `None` y sin reintentos.

**Criterios de aceptación**
- Given una sesión que recibe `Stop`, Then se solicita `ctx` de su `transcript` y el `Snapshot` siguiente trae `ctx_tokens` (test con helper simulado).
- Given helper antiguo o transcript ilegible, Then `ctx_tokens = None` y la sesión sigue funcionando (AC2 de FR-104).
- Given 6 sesiones en reposo, Then el modelo no pide nada ni programa temporizadores (test de `reconcile_due` y del driver: 0 peticiones sin evento).
- Given dos versiones de fixture de transcript, Then el modelo acepta ambas (AC3).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 149, H2): en `ctx`, una ruta inexistente invalida todo el lote con `ERROR invalid`. La app debe tratarlo mostrando «n/d» y no romper; considerar pedir solo rutas existentes.
