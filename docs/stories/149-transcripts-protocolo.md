# 149 — Protocolo y helper de transcripts (contexto e historial)
**Objetivo:** Añadir el mensaje aditivo `TRANSCRIPT_REQ 0x17` / `TRANSCRIPT_DATA 0x97` (feature `transcripts`) y su implementación en `agm-helper` con dos operaciones de solo lectura: `ctx` (tokens de contexto por transcript) e `history` (lista de sesiones de un proyecto).
**Cubre:** FR-104, FR-105 (S325–S327) · architecture §18.
**Referencias:** docs/architecture.md §18.1–18.2; `crates/agm-proto/src/lib.rs` (patrón `SEARCH_*`, `HelloOk.features`, tests de compatibilidad con `HelloOk` antiguo); `crates/agm-helper/src/{main.rs,usage.rs,search.rs}` (lectura acotada, `LockOk`); `agm-core/src/claude.rs` (tolerancia).
**Dependencias:** —. **Paralelizable con:** 148.
**Archivos a tocar:** `crates/agm-proto/src/lib.rs`, `crates/agm-helper/src/{main.rs,transcripts.rs}`, fixtures en `crates/agm-helper/tests/fixtures/transcripts/` (2 versiones de formato).
**No tocar:** `PROTO_VERSION` (sigue 1); `agm-core`/`agm-ui`; `usage.rs` (no cambia su caché).

**Supuestos**
- S325: `TRANSCRIPT_REQ{op: "ctx"|"history", paths?, cwd?, limit?}`; feature `transcripts` en `HelloOk`; helper antiguo ⇒ `ERROR invalid` y la app degrada a «n/d».
- S326: `ctx` lee la cola (≤ 256 KiB) de cada ruta y devuelve `{path, tokens, model, turns, ts}` con tokens = input + cache_read + cache_creation de la última línea `assistant` (`message.usage`); campos ausentes ⇒ `None`.
- S327: `history` lista `~/.claude/projects/<cwd con no alfanuméricos → ->/*.jsonl` (si el directorio no existe, busca el campo `cwd` en la cabecera); por archivo `{id, title, mtime, size, messages?}`; título = `ai-title` de la cola, si no el primer prompt de la cabeza (≤ 64 KiB), recortado a 120 car.; `messages` = conteo perezoso solo de los ids pedidos (tope 8 MiB leídos por archivo ⇒ `capped`). Tope 500 sesiones.
- Privacidad: solo lectura, nada sale de la máquina, sin contenido de sesiones/transcripts en logs ni en caché de disco (architecture §18, R100).

**Criterios de aceptación**
- Given una ruta fuera de `~/.claude/projects` o con `..`/enlace que escapa (ruta canónica), Then `ERROR invalid` y no se lee nada.
- Given un transcript de 50 000 líneas, Then `ctx` lee ≤ 256 KiB y devuelve los tokens de la última línea `assistant`; con las 2 versiones de fixture (campos distintos/ausentes) no falla (`None` donde falte).
- Given 200 transcripts, Then `history` devuelve metadatos sin cargar archivos enteros y sin escribir nada en disco (test: ni caché ni logs con texto de mensajes).
- Given un `HelloOk` antiguo, Then no incluye la feature `transcripts`; `PROTO_VERSION == 1` (test).
- Given ids de sesión con caracteres no seguros en el nombre de archivo, Then se omiten (solo `[0-9A-Za-z_-]{1,64}`).
- `scripts/check.sh` verde; tests puros sin gpui donde aplique. QA focalizado (funcional + tests): **sin mediciones de rendimiento** (solo la 170, S340).

## 🔗 Relacionado
[[architecture]] §18 · `docs/prd.md` §2j
