# 153 — Historial de sesiones y reanudar: modelo y lanzamiento
**Objetivo:** Modelo puro del historial (`agm_core::history`: filtro por texto/fecha, orden, estado vacío), cliente del helper para `op:"history"`, y el lanzamiento de un panel con `claude --resume <id>` mediante un argumento de primer arranque no persistido.
**Cubre:** FR-105 (S327, S328) · architecture §18.
**Referencias:** docs/architecture.md §18.1–18.2; `agm-core/src/{recover.rs (launch_line),model.rs (Tab),helper_client.rs}`; `agm-app/src/main.rs` (`make_term`); `agm-ui/src/panes.rs` (`cmd_for`); story 149.
**Dependencias:** 149. **Paralelizable con:** 152.
**Archivos a tocar:** `crates/agm-core/src/{history.rs,recover.rs,model.rs,helper_client.rs,lib.rs}`, `crates/agm-app/src/main.rs` (solo `make_term`).
**No tocar:** `agm-ui`; `--continue` y la recuperación existentes (no cambian de comportamiento).

**Supuestos**
- S328: `Tab.first_args: Vec<String>` con `#[serde(skip)]`; `launch_line(cmd, recover, first_args)` lo añade solo al primer arranque (`exec claude --resume <id>`); la recuperación posterior sigue con `--continue` (la sesión reanudada es la más reciente de la carpeta).
- `history::valid_id`: `[0-9A-Za-z_-]{1,64}`; rechazo antes de construir cualquier línea (FR-47 AC3).
- Privacidad: solo lectura, nada sale de la máquina, sin contenido de sesiones/transcripts en logs ni en caché de disco (architecture §18, R100).

**Criterios de aceptación**
- Given 200 sesiones simuladas, Then el modelo filtra por texto y fecha y ordena por mtime descendente; sin sesiones ⇒ estado vacío (AC4).
- Given el id `abc'; rm -rf ~` o `../x`, Then `valid_id` lo rechaza y no se genera ninguna línea de lanzamiento (AC3).
- Given `first_args = ["--resume", "<id>"]`, Then `launch_line` produce `exec claude --resume <id>` y sin `first_args` es idéntica a la actual (test de regresión de `--continue`, AC5).
- Given helper sin feature `transcripts`, Then el cliente devuelve «requiere actualizar el helper» sin error fatal.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
