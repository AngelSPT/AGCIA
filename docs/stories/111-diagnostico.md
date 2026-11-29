# 111 — Diagnostico
**Objetivo:** Menú Ayuda → «Diagnóstico»: abrir el log, abrir su carpeta y «Copiar información» (versiones y entorno).
**Cubre:** FR-86 · —.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 110.
**Paralelizable con:** 116.
**Archivos a tocar:** `agm-core/src/diag.rs` (`info_text`), `agm-ui/src/tabs/menus.rs`, `agm-core/src/file_menu.rs`.
**No tocar:** `helper_install` (solo se llama), `agm-proto`.
**Alcance — incluye:**
- `info_text(Versions) -> String` puro con «n/d»: AGCIA, helper (de `HelloOk`/`--version`), tmux, distro, SO, tema.
- tmux/distro por una invocación `WslRun` con timeout 3 s fuera del hilo de UI; sin WSL el menú sigue funcionando.
- «Abrir log» lo muestra en el editor interno; «Abrir carpeta» usa `shellopen`.
**No incluye:** No incluye: envío de informes, volcado de configuración sensible.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Bloqueo de UI al consultar WSL (R69 de §15): siempre asíncrono.
2. No incluir rutas del usuario en el texto copiado más allá de lo necesario.

**Criterios de aceptación**
- Given «Copiar información», Then el portapapeles tiene las 4 versiones (o «n/d») (AC1).
- Given «Abrir log», Then se ve en el editor (AC2).
- Given sin WSL, Then el menú funciona y muestra «n/d» (AC3).
- Given un `WslRun` con retardo, Then la UI no se congela.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias de `info_text` y del doble con retardo. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-86.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
