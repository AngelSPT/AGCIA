# 141 — Contenido de HEAD: protocolo y helper
**Objetivo:** Mensaje aditivo `GIT_SHOW_REQ 0x16`/`GIT_SHOW_DATA 0x96`, feature `git_show`, y su equivalente local en Windows.
**Cubre:** FR-98 (S231, S312) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (e); `agm-git` (`exec`, `proc::command`), `agm-helper/src/gitagents.rs`, `agm-proto`.
**Dependencias:** —. **Paralelizable con:** 140.
**Archivos a tocar:** `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/{main,gitagents}.rs`, `crates/agm-git/src/lib.rs`, `crates/agm-core/src/helper_client.rs`.
**No tocar:** `agm-ui`.

**Supuestos**
- `git show HEAD:<ruta relativa>` con timeout 3 s y tope 8 MiB; fuera de repo, archivo sin seguimiento o sin git ⇒ respuesta `none` (sin error).
- Ruta saneada contra `..` y absolutas.

**Criterios de aceptación**
- Given un archivo versionado, Then devuelve el contenido de `HEAD`.
- Given archivo nuevo, fuera de git o sin git, Then `none` sin error.
- Given ruta con `..`, Then rechazada.
- Test de aditividad: `PROTO_VERSION==1` y `HelloOk` antiguo sin `git_show` se parsea.
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
