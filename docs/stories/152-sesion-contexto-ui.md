# 152 — Contexto y tokens en la fila de sesión
**Objetivo:** Mostrar en cada fila del panel de sesiones el uso de contexto (% si hay ventana, si no tokens), con el token de aviso del tema desde 80 %, y «n/d» sin dato.
**Cubre:** FR-104 (S326) · architecture §18.
**Referencias:** docs/architecture.md §18.2; `agm-ui/src/panel_view.rs` (fila de sesión); `agm-theme` (`status.warn`); NFR-9 (solo tokens de tema); story 151.
**Dependencias:** 151. **Paralelizable con:** 153.
**Archivos a tocar:** `crates/agm-ui/src/panel_view.rs` (+ tests de formato en `agm-core` si procede).
**No tocar:** Modelo (151); `usage_view`; colores literales.

**Supuestos**
- Formato en español con `usage::fmt_tokens`; el color nunca va solo (texto + glifo + color, UX §5).
- Capturas QA en los 3 temas (NFR-8/9).

**Criterios de aceptación**
- Given una sesión con 150 000 de 200 000 tokens, Then la fila muestra 75 % y, con 170 000, 85 % con el token `warn` (AC1, AC5).
- Given una sesión sin dato, Then muestra «n/d» sin romper el diseño (AC2).
- Given los 3 temas, Then el texto cumple contraste (NFR-8) y no hay colores literales (NFR-9).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j

> Nota del orquestador (QA 151, L1): un fallo transitorio (`busy`/timeout) borra el `ctx_tokens` previo y la UI parpadea a «n/d» hasta el siguiente evento. Preferible conservar el último valor válido (p. ej. marcarlo como antiguo) en vez de mostrar «n/d».
