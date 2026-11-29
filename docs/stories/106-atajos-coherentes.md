# 106 — Atajos coherentes
**Objetivo:** Registro de atajos sin colisiones ni teclas problemáticas, y Ctrl+1…9 para cambiar de proyecto.
**Cubre:** FR-90 (a) · S221, S226, S287.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** —.
**Paralelizable con:** 103.
**Archivos a tocar:** `crates/agm-core/src/shortcuts.rs`, `agm-ui/src/{keys.rs,input_gate.rs}`, `agm-ui/src/tabs/keys.rs`, `docs/manual-usuario.md` (solo filas de atajos).
**No tocar:** Ajustes (107), paleta (108), `settings_view`.
**Alcance — incluye:**
- Resolver los pares `Ctrl+Shift+D`=`B` y `Ctrl+Shift+E`=`N` (el más reciente pasa a un chord libre, S287), `Alt+Z` (overlay NVIDIA), `Ctrl+Alt+U` (AltGr) y `F1` (solo si nadie lo usa).
- `Ctrl+Shift+F` deja de alternar el árbol: `Ctrl+B` fuera del terminal (R85) y alternativa dentro del terminal fijada en el registro; `Ctrl+Shift+F` queda reservado (búsqueda, v1.8).
- `Ctrl+1…9` = proyecto N (global, sin AltGr); con menos proyectos no hace nada.
- Rechazo de `Ctrl+Alt+<tecla imprimible>` cuando el teclado informa AltGr (AC4); test que recorre el registro: 0 colisiones por ámbito; `resolve(chord, scope)` para la 107.
**No incluye:** No incluye: reasignación por el usuario (107), paleta (108).

**Riesgos técnicos que Dev y QA deben cubrir**
1. `Ctrl+B`/`Ctrl+1…9` frente a readline, tmux y vim (R85).
2. El manual y el registro deben seguir sincronizados (test existente).
3. Cambios de chord rompen memoria muscular: documentar en la story y el manual.

**Criterios de aceptación**
- Given el registro, Then 0 colisiones por ámbito (AC1).
- Given 3 proyectos, When Ctrl+3, Then se activa el 3.º; con 2, no pasa nada (AC2).
- Given AltGr+tecla, Then no dispara atajos (AC4).
- Given `Ctrl+Shift+F`, Then ya no alterna el árbol.
- Given el manual, Then el test de sincronía con el registro pasa (AC5).
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias del registro y de `input_gate`. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-90 (a).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
