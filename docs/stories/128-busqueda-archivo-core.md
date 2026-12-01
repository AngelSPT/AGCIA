# 128 — Núcleo de búsqueda en archivo e ir a línea
**Objetivo:** Módulo puro `agm_core::search`: consulta (mayúsculas, palabra, regex), coincidencias en caracteres, siguiente/anterior, plan de reemplazo y parseo de «n[:col]».
**Cubre:** FR-95 (S228, S309, S310) · architecture §17.
**Referencias:** docs/prd.md §2i; docs/architecture.md §17 (b); `Cargo.toml` de `agm-core` (alta de `regex` 1).
**Dependencias:** —. **Paralelizable con:** 129.
**Archivos a tocar:** `crates/agm-core/src/search.rs` (nuevo), `lib.rs`, `crates/agm-core/Cargo.toml`, `deny.toml` si hace falta.
**No tocar:** `agm-ui`, `editor.rs`.

**Supuestos**
- `find_all(text,&Matcher,limit)` trabaja sobre `&str` y devuelve rangos en caracteres (tabla de desplazamientos por línea, no O(n²)).
- `replace_plan` expande `$1`/`${name}` solo en modo regex.

**Criterios de aceptación**
- Given texto con LF y CRLF, Then los rangos son correctos en caracteres (UTF-8 multibyte incluido).
- Given regex inválida, Then `QueryError` con mensaje, sin pánico.
- Given «palabra completa» y mayúsculas, Then las combinaciones se comportan según tabla de casos (≥ 20).
- Given `parse_goto` con «42:7», «9999», «», «abc», «0», Then acota o rechaza correctamente.
- `cargo deny check` verde con `regex` (R98).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (diferidas al cierre de v1.9, S321).

## 🔗 Relacionado
[[architecture]] §17 · `docs/prd.md` §2i
