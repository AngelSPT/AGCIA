# 80 — Enlaces de ruta: detector puro y apertura de destinos
**Objetivo:** Núcleo sin UI de terminal de v1.5: el detector puro `termlink` (rutas, sufijos de línea/col, URLs, OSC 8 `file://`), el abridor seguro de URLs `shellopen::open_url` y la apertura de destinos en el visor (`TabsView::open_at`, `CodeView::goto`/`pending_goto`, revelar carpetas, fuera de proyecto, toasts). Aún sin gesto ni subrayado (story 82).
**Cubre:** FR-65 (núcleo: gramática y variantes), FR-67, FR-69 (URLs) · S183, S185 (no aplica aún), S186, S187, S189.
**Referencias:** architecture §13.2, §13.5; S191, S198, S199, S200, S201; R50, R53.
**Dependencias:** —
**Paralelizable con:** 81 (ola 1). Archivos disjuntos; **única coincidencia**: la línea `mod` en `crates/agm-core/src/lib.rs` (una línea cada una; la segunda en fusionar resuelve el conflicto trivial).
**Archivos a tocar (80):** `crates/agm-core/src/termlink.rs` (nuevo), `crates/agm-core/src/shellopen.rs` (nuevo), `crates/agm-core/src/lib.rs` (solo `mod termlink; mod shellopen;`), `crates/agm-core/Cargo.toml` (feature `Win32_UI_Shell` de `windows`), `crates/agm-ui/src/tabs.rs`, `crates/agm-ui/src/code_view.rs` (+ `code_view/` si el módulo ya existe).
**No tocar (son de la 81):** `agm-proto`, `agm-helper`, `helper_client.rs`, `tree.rs`, `tmuxscroll.rs`, `linkcheck.rs`. Ni `term_view.rs` (82).
**Alcance — incluye:**
- `termlink::detect(text: &[char], at: usize) -> Option<Cand>` sobre una línea lógica; `Cand { start, end, kind: Path|Url, raw, line, col }`. Gramática de §13.2: comillas/backticks/«» simétricas (≤ 512 car., admiten espacios), token sin blancos ni delimitadores, recorte de openers a la izquierda (`Read(`, `[`, `{`, `=`) y de cerradores/puntuación final (`. , ; : ! ? ) ] }`; `)`/`]` solo si desbalanceados), formas absoluta/`~`/`./`/`../`/`X:\`/`X:/`/UNC `\\wsl.localhost\<d>\`/`\\wsl$\`/relativa con `/` o extensión con letra (descarta `1.5`, `v1.2.3`, `e.g.`), longitud ≤ 1024; sufijos `:L`, `:L:C`, `:L-L2` y `(línea|linea|line|ln L[, col|c C])`, `, line L`; el prefijo de unidad `C:` se reconoce antes que el sufijo.
- URLs `http(s)://` (sin distinguir mayúsculas, ≤ 2048, ASCII imprimible sin `" < > \`` ni blancos, host no vacío), sin comprobar existencia.
- `termlink::osc8_target(uri) -> Option<Cand-like>`: `http(s)` → URL; `file:///` y `file://localhost/` → ruta (decodificación `%`); cualquier otro esquema → `None`.
- `termlink::variants(&Cand, bases: &Bases) -> Vec<Resolved>`: ruta POSIX absoluta WSL (`model::to_wsl` para `C:\` y UNC de la misma distro; UNC de otra distro o de red → descartado; `~` con `Bases.home`; relativa contra [cwd del panel, raíz del proyecto], ese orden); ≤ 8 variantes, ordenadas por prioridad (gana el cwd).
- `termlink::Target` (`File{root, full, line, col}`, `Dir{..}`, `Url(String)`) y la conversión `Resolved → Target` (dentro del proyecto con `treeops::translate` a la raíz de la pestaña; fuera, `Root::Wsl{distro}` si POSIX o `Root::Local` si `C:\…`; `/mnt/c/x` ⇒ `C:\x`).
- `shellopen::open_url(&str) -> Result<(), OpenError>` con `ShellExecuteW("open")`, revalidando esquema `http|https`, longitud, ASCII, host; nunca por `cmd`/`start`. Fuera de Windows, no-op con error (para que compile y pase en WSL).
- `CodeView::goto(line, col)` (1-based, acotado al final del archivo y de la línea, `scroll_to_item`) y `pending_goto: Option<(u32,u32)>` aplicado al recibir `Loaded`.
- `TabsView::open_at(root, full, Option<(line, col)>)`: si el visor ya muestra esa ruta, solo `goto` + foco (conserva el búfer sin guardar, sin duplicar); si no, `make_viewer` con `pending_goto`; sin sufijo, línea 1; imagen → visor de imágenes (flujo existente); binario/no editable → aviso de FR-38; archivo inexistente al abrir → toast «No se puede abrir <ruta>» (sin pánico).
- Carpeta: `TabsView::open_target(Target::Dir)` → `TreeView::reveal` (+ `toggle_tree` y foco, como `CodeEvent::Reveal`) **sin emitir `OpenFile`** ni cambiar el visor; carpeta fuera de la raíz → toast informativo. Ruta fuera del proyecto: se abre si existe y es legible (WSL de la misma distro o Windows), nombre completo en la cabecera, sin tocar el árbol; no accesible → toast.
- Todos los textos de toasts por el mecanismo de textos existente (NFR-9); sin color ni tamaño literal.
**No incluye:** gesto, hover, subrayado ni cursor; consulta de existencia (`STAT`, `cwd`) — la 81; `TermEvent::OpenLink` — la 82; OSC 8 desde la rejilla (lectura de `Cell::hyperlink()`) — la 82.

**Riesgos técnicos que Dev y QA deben cubrir**
1. Falsos positivos y cortes de la gramática (R50): `1.5`, `v2.0`, `e.g.`, `(app)/page.tsx`, `[id]`, `a_(b).rs`, URLs de Wikipedia con paréntesis, `Tool(ruta)` cortando en `(`.
2. Inyección y esquemas peligrosos en `open_url` (R53): `file:`, `javascript:`, `ms-msdt:`, `\\host\x`, CR/LF, `%00`, hosts vacíos, > 2048.
3. `open_at` sobre un archivo ya abierto con cambios sin guardar: no recargar ni perder el búfer; `pending_goto` aplicado una sola vez y solo a la carga correcta (pestañas rápidas).
4. Conversión WSL↔Windows y fuera de proyecto (`C:\…` vs `/mnt/c/…`, S186) y carpeta sin emitir `OpenFile`. **Windows real** para `open_url` y la apertura con proyecto WSL y Windows.

**Criterios de aceptación**
- Given cada formato (absoluta POSIX, `~/`, `./`, `../`, `src/a.rs`, `C:\x\a.rs`, `C:/x/a.rs`, UNC `\\wsl.localhost\<d>\…`, con `:12`, `:12:5`, `:12-20`, `(línea 12)`, `(línea 12, col 3)`, `, line 12`, y dentro de comillas, backticks, `Read(…)`, `Update(…)`, `[…]`, `«…»`), When se llama a `detect`, Then devuelve ruta y línea/col correctas (FR-65 AC1; tests puros sin GPUI).
- Given `src/a.rs:12:5.`, Then el candidato es `src/a.rs` con 12:5 sin el punto final (FR-65 AC4).
- Given un nombre con espacios, Then solo es candidato si va entrecomillado o entre backticks (FR-65 AC5; S201).
- Given una ruta relativa que existe en cwd y en raíz, Then `variants` lista primero la del cwd (FR-65 AC3; la comprobación real de existencia la hace la 81).
- Given `a.rs:42:7`, When se llama a `open_at`, Then abre el archivo con el cursor en 42:7 (acotado al final) y el panel de código recibe el foco (FR-67 AC1); sin sufijo, línea 1.
- Given un PNG, Then abre el visor de imágenes (FR-67 AC2); un binario, el aviso de FR-38.
- Given una carpeta de la raíz, Then se despliega, selecciona y hace visible en el árbol sin abrir visor ni emitir `OpenFile` (FR-67 AC3).
- Given un archivo abierto con cambios sin guardar, When se abre otra vez con `:línea`, Then se enfoca, el cursor se mueve y el búfer se conserva (FR-67 AC4).
- Given `C:\…\a.rs` en un proyecto WSL, Then abre el mismo archivo que `/mnt/c/…/a.rs` (FR-67 AC5; S74/S124).
- Given un archivo borrado entre el hover y el clic, Then toast «No se puede abrir <ruta>» y sin pánico (FR-67 AC6).
- Given una ruta fuera del proyecto accesible, Then se abre con nombre completo en la cabecera y sin tocar el árbol; inaccesible → toast (FR-67; S186).
- Given `https://example.com/a?b=1)`, Then el candidato es `https://example.com/a?b=1` y `open_url` lo abre en el navegador de Windows (FR-69 AC1).
- Given `file:///etc/passwd`, `javascript:…`, `ms-msdt:…`, `\\host\x`, CR/LF o `%00` como texto o como destino OSC 8, Then no son candidato `Url` ni llegan a `open_url` (FR-69 AC2; R53). `file:///…` OSC 8 se trata como ruta.
- Given `scripts/check.sh`, Then pasan tests, clippy, `cargo deny`, `no_literals` (NFR-9) y los pares de contraste (NFR-8). NUNCA `cargo fmt`.
- Given que termina la prueba en Windows, Then se borran la copia de `scripts/sync-win.sh`, su `target\`, ejecutables y temporales (CLAUDE.md); tras fusionar se borra el `target/` del worktree.
**Pruebas:** unitarias puras de `termlink` (corpus por formato, falsos positivos, unión de variantes, `Target`), de `shellopen` (validación; la llamada real solo en Windows) y de `CodeView::goto` (acotado). Prueba en Windows real: apertura de archivo, imagen, carpeta y URL desde un arnés mínimo o llamada directa a `open_at`. QA FOCALIZADO ≤ 40 min (S84): diff + documentos + solo los criterios de riesgo no verificados por Dev; SIN mediciones de rendimiento (solo la 83). QA valida contra PRD §2f y architecture §13, no solo que funcione.
**Cómo verificar:** `scripts/check.sh` y las pruebas citadas.
**Notas de arquitectura:** §13.2, §13.5, R50, R53.

## 🔗 Relacionado
[[79-cierre-v1-4-nfr]] · [[81-enlaces-stat-cwd-helper]] · [[82-enlaces-gesto-terminal]] · [[83-cierre-v1-5-nfr]] · `docs/prd.md` §2f · `docs/architecture.md` §13
