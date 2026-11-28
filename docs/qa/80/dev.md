# Story 80 — notas de Dev para QA

## Qué se hizo
- `agm-core/src/termlink.rs`: `detect`, `osc8_target`, `variants`, `Target`, `target_for` (puro, sin E/S).
- `agm-core/src/shellopen.rs`: `validate_url` + `open_url` (`ShellExecuteW("open")`; fuera de Windows devuelve `Unsupported`).
- `agm-core/Cargo.toml`: features `Win32_UI_Shell` y `Win32_UI_WindowsAndMessaging` (esta última por `SW_SHOWNORMAL`).
- `agm-ui/src/code_view.rs` (+ `editing.rs`): `goto`, `clamp_goto`, `pending_goto` (una sola vez, en `Loaded`), `goto_col` (columna al instalarse el editor), `shows`, `open_from_link`, `CodeEvent::LoadFailed`.
- `agm-ui/src/tabs.rs`: `open_at`, `open_target`, `reveal_dir`, `focus_viewer`, `LinkOpen` y pasos de script (solo `test-hooks`): `openat:<in|wsl|win>|<ruta>[|L[|C]]`, `opendir:<…>|<ruta>`, `openurl:<url>`, `linktext:<texto>` (detect → variants → target_for → open_target).

## Decisiones / desviaciones
- El «toast» «No se puede abrir <ruta>» es `WorkspaceView.notice` (barra de avisos en la cabecera), no un toast WinRT. Los textos van como `format!` en `tabs.rs`; no hay color ni tamaño literal.
- Archivos fuera del proyecto: `Root` con `path` vacío (la cabecera muestra la carpeta completa); no se persisten en `Tab::file` ni usan el hub de vigilancia del árbol.
- `open_at` con el editor sucio en OTRO archivo: pide guardar (`guard_viewer`) y recupera raíz/posición en `open_file` vía `link_open`.
- Un comillado con espacios y forma relativa (`"mira src/a.rs"`) se toma entero (el filtro de existencia es de la 81).
- `variants` solo normaliza; no consulta existencia. `Bases.home`/`cwd` las aporta la 81/82.
- Falsos positivos aceptados: `example.com`, `and/or` salen como ruta relativa (los filtra la existencia).

## Cobertura de tests
- `cargo test -p agm-core --lib termlink shellopen`: corpus por formato, sufijos, comillas, R50, URLs (R53), OSC 8, variantes (prioridad cwd), `target_for` WSL/Windows.
- `cargo test -p agm-ui --lib`: `clamp_goto`.

## Riesgos a mirar (QA focalizado)
1. R53: `validate_url` rechaza `\`, `@` en autoridad, `%00`, no ASCII, > 2048.
2. `pending_goto` solo en la carga correcta (se consume con `take()`).
3. `open_at` sobre archivo ya abierto: solo `goto` + foco; búfer sin guardar intacto.
4. Carpeta: no emite `OpenFile`.

## Windows real (sin entrada inyectada; AGM_TEST_SCRIPT con test-hooks, proyecto WSL, helper propio, socket `-L agm-d80-t`)
Verificado en el log de la app (dos pasadas):
- `openat:in|a.rs|3|2` => editor con cursor (2,1) 0-based = 3:2; tras teclear (sucio) `openat …|5|1` => cursor (4,0), sigue sucio, sin recargar; sin sufijo => (0,0); `99|99` => (9,19) (acotado a fin de archivo y de línea).
- PNG => modo imagen; binario => visor binario (FR-38); archivo inexistente => aviso «No se puede abrir /tmp/…/nope.rs» (sin pánico).
- Carpeta de la raíz (`opendir:in`) => no cambia el visor, sin `OpenFile`, sin aviso; carpeta fuera => aviso «La carpeta está fuera del proyecto».
- Fuera del proyecto: WSL (`/tmp/agm-d80/out/o.txt`, 2:1) y Windows (`C:\…\w.rs`) con ruta completa; `linktext:/mnt/c/…/w.rs:3:1` => `Root::Local`, `C:\…\w.rs`, cursor (2,0).
- URL: `file:///etc/passwd` => «esquema no permitido»; `https://example.com` => `ShellExecuteW` sin error (se abrió una pestaña en el navegador predeterminado; no se pudo cerrar sin inyectar entrada: ciérrala a mano).
No verificado en real: reveal visual del árbol y foco con ratón (es de la 82).
