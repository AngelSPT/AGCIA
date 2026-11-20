# 14 — Visor de código con resaltado
**Objetivo:** abrir un archivo del árbol en un visor de solo lectura con resaltado y apertura rápida.
**Cubre:** FR-6, FR-9 (archivo abierto).
**Dependencias:** 13, 10.
**Alcance — incluye:** `syntect` (S17; licencias MIT/Apache, verificar con `cargo deny`); búsqueda rápida por nombre (Ctrl+P); archivos grandes truncados con aviso; archivo abierto persistido. **No incluye:** edición (FR-17, v1).
**Criterios de aceptación**
- Given un `.rs`, `.py` y `.xml`, When los abro, Then se resaltan según lenguaje y la apertura < 100 ms para 1 MB.
- Given Ctrl+P, When escribo parte del nombre, Then salta al archivo.
- Given cerrar/reabrir, Then el archivo abierto se restaura.
**Cómo verificar:** manual con 3 archivos; `cargo deny check licenses`; test de carga con 1 MB.
**Notas de arquitectura:** A6 (architecture §7); crate `agm-ui`, formato de archivo abierto en `state.json`.

## Ronda 2 (Dev) — decisiones
- Ctrl+P sin modelo de árbol (arranque con `tree_hidden` y árbol aún no mostrado): la tecla NO se consume y sigue al terminal; tras mostrar el árbol una vez, la paleta funciona.
- Con la paleta abierta el terminal sigue enfocado y recibiría el texto de WM_CHAR/IME (teclas muertas, AltGr): `TermView` lo descarta mientras `set_input_blocked(true)`.
