# 100 — Temas claro vscode
**Objetivo:** Añadir los temas Claro y VS Code como datos con los mismos tokens, con contraste NFR-8 y `no_literals` verificados para cada tema, incluidas la paleta ANSI y la sintaxis.
**Cubre:** FR-82 · S213, S214, S225, S276.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 99.
**Paralelizable con:** 102.
**Archivos a tocar:** `agm-theme/src/{light.rs,vscode.rs,lib.rs}`, `agm-theme/tests/{contrast,no_literals,titlebar}.rs`, `agm-theme/examples/pares.rs`.
**No tocar:** Consumidores en `agm-ui`/`agm-core` (ya migrados en la 99), `theme-allow.txt` salvo que un literal de agm-theme lo exija.
**Alcance — incluye:**
- `light.rs` (fondos `#FFFFFF/#F3F3F3`, texto oscuro, acentos de marca oscurecidos) y `vscode.rs` (`#1E1E1E/#252526`, acento `#007ACC`) con TODOS los campos de `Theme` (colores propios; resto `..METRICS`).
- `terminal.{fg,bg,cursor,selection,ansi[16]}`, `syntax`, `icon`, `git`, `usage`, `image`, `status`, `scrim`, sombras y scrollbars legibles por tema (S225).
- Tests: `contrast` y `PAIRS` iteran `THEMES` (mensaje con tema+par); paridad de métricas; huella de DARK sin cambios; los 3 se registran en `THEMES` y `ThemeId`.
- Documentar en el informe los pares ajustados por contraste (S214: contraste manda sobre fidelidad).
**No incluye:** No incluye: selector en UI (104), tokens de color de pestaña (115), tema que sigue al sistema, editor de temas.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Blanco sobre `#007ACC` ≈ 4,1:1 (R78): usar el par que cumple y ajustar el tono mínimo.
2. Salida de TUIs con 24-bit/256 en Claro (R77): solo se garantiza fg/bg/ANSI-16.
3. Que el test no itere un solo tema por descuido: un tema roto a propósito debe fallar.

**Criterios de aceptación**
- Given cada tema, Then todos los pares de `PAIRS` cumplen texto ≥ 4,5:1 y componentes/foco ≥ 3:1 (FR-82 AC1).
- Given el escáner `no_literals`, Then 0 literales fuera de `agm-theme` (AC2).
- Given los 3 temas, Then las 16 ANSI y el fg/bg por defecto son legibles sobre el fondo del terminal del tema (AC4, test de contraste ANSI vs `terminal.bg`).
- Given `THEMES`, Then las métricas no-color son idénticas y DARK conserva su huella.
- Pruebas visuales (capturas de las pantallas en los 3 temas) quedan para 104 (selector) y cierre.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias en `agm-theme` (sin gpui). QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-82.

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
