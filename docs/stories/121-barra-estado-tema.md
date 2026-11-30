# 121 — Barra de estado con color propio del tema (azul en VS Code)
**Objetivo:** La barra de estado inferior usa un token propio `status_bar { bg, fg, fg_muted, hover }` en vez de `bg.base`. En VS Code es azul `#007ACC` con texto blanco (como VS Code real); en Oscuro y Claro conserva el aspecto actual (mismos valores que hoy: píxeles idénticos).
**Origen:** QA 100, observación D1 (MEDIA): PRD FR-82/S214 piden el azul de VS Code en la barra de estado y hoy es `bg.base` en los 3 temas. Petición original del usuario: «VS CODE (el azul de vs code)».
**Referencias:** PRD §2h FR-82, S214; architecture §16; `docs/qa/100.md`, captura `docs/qa/100-vscode.png`; barra en `crates/agm-ui/src/…/render.rs` (localízala con grep).
**Dependencias:** 100 (fusionada). **Paralelizable con:** 102.
**Archivos a tocar:** `crates/agm-theme/src/{lib,dark,light,vscode}.rs` (+ tests de contraste/paridad: los pares nuevos `status_bar.fg`/`fg_muted` sobre `status_bar.bg` y `hover`), el render de la barra de estado en `agm-ui`.
**No tocar:** `md_view` (102), `agm-md`.

**Supuestos**
- S300: todo lo que se pinta en la barra (ruta, rama git, contadores M/?, nº de sesiones, indicadores de uso/estado) usa `status_bar.fg`/`fg_muted`; indicadores de color semántico (p. ej. error/aviso) deben seguir legibles sobre azul (≥ 3:1 para iconos/indicadores, 4,5:1 para texto) o pasar a `status_bar.fg`.
- S301: el borde superior de la barra en VS Code desaparece o se funde con el azul (como en VS Code); en Oscuro/Claro igual que hoy.

**Criterios de aceptación**
- Given tema VS Code, Then la barra de estado es `#007ACC` con texto blanco legible (≥ 4,5:1) y todos sus elementos legibles (captura `docs/qa/121-vscode.png`).
- Given Oscuro o Claro, Then la barra se ve igual que antes (valores idénticos al `bg.base`/fg actuales).
- Given cambio de tema en caliente, Then la barra se repinta con el nuevo color.
- Tests de contraste sobre `BUILTIN` incluyen los pares de la barra; `no_literals` verde; `scripts/check.sh` verde.
