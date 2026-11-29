# 107 — Atajos reasignables
**Objetivo:** Reasignar atajos desde Ajustes con detección de conflictos, persistido en `[keys]`.
**Cubre:** FR-90 (b) · S286, S287.
**Referencias:** architecture §16 (16.2, 16.4 riesgos R75–R88, 16.5 supuestos S273–S290); PRD §2h.
**Dependencias:** 104, 106.
**Paralelizable con:** 113.
**Archivos a tocar:** `agm-core/src/shortcuts.rs` (`KeyChord`, tabla efectiva), `agm-core/src/settings.rs` (`[keys]`), `agm-ui/src/settings_view/keys_tab.rs`, `agm-ui/src/keys.rs`.
**No tocar:** Registro de defectos (106), manual (116).
**Alcance — incluye:**
- `KeyChord` puro (parse/format; normaliza orden de modificadores); tabla efectiva = defecto ⊕ `[keys]`.
- UI: lista del registro por ámbito, «Grabar atajo», conflicto por ámbito rechazado con mensaje que nombra el comando en conflicto, «Restablecer» por fila y global.
- Comandos protegidos (Ajustes, paleta) no desasignables (R84); `[keys]` inválido ⇒ defecto con aviso (103).
**No incluye:** No incluye: atajos de varios pasos (chords tipo Emacs), importar keymaps de VS Code.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Quedarse sin acceso a Ajustes o paleta (R84).
2. AltGr y layouts no US al grabar chords.

**Criterios de aceptación**
- Given reasignar un comando a un chord libre, Then se aplica de inmediato y persiste (AC3).
- Given un chord ya usado en el mismo ámbito, Then se rechaza con mensaje.
- Given `[keys]` con valor inválido, Then se usa el defecto y hay aviso.
- Given «Restablecer», Then vuelve el registro por defecto.
- Given el test de registro, Then sigue en 0 colisiones con overrides aplicados.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y contrastes (NFR-8) en todos los temas disponibles. NUNCA `cargo fmt` (S248).
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** Unitarias de `KeyChord`/conflictos/tabla efectiva. QA FOCALIZADO ≤ 40 min (S84).
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §16, FR FR-90 (b).

## 🔗 Relacionado
[[architecture]] §16 · `docs/prd.md` §2h
