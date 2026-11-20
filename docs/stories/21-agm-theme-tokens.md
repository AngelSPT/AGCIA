# 21 — Crate `agm-theme`: tokens, contraste y test de literales
**Objetivo:** crear el sistema visual como datos puros (solo tema oscuro) con las puertas automáticas NFR-8 y NFR-9.
**Cubre:** FR-21 (tokens), NFR-8, NFR-9 (test); S32(b), S33.
**Dependencias:** 20 (deuda UX; evita conflictos en `agm-ui`). Hito v1-02.
**Alcance — incluye:**
- Crate `agm-theme` sin dependencias ni `gpui`: `Theme` con roles `bg`, `fg`, `border`, `accent` (base `#D9A07A` solo acento/foco/selección), `focus`, `selection`, `status{ok,warn,error,info,working,waiting}{fg,tint}`, `terminal{fg,bg,cursor,ansi[16]}`, `syntax{…}`; escala tipográfica `xs 11 … xl 20`, espaciado `s1..s6` (4–32), radios `sm/md/lg`, bordes `hairline`, 2 niveles de elevación, constantes de movimiento (≤ 150 ms). Un único `&'static Theme` oscuro.
- `PAIRS` con mínimo por par (texto 4,5:1; componente/foco 3:1) y test WCAG: todo token `fg`/`status`/`syntax` aparece en algún par; `terminal.ansi` sobre `terminal.bg` ≥ 3:1 salvo «negro brillante» documentado.
- `tests/no_literals.rs`: recorre `agm-ui/src` y `agm-app/src` y falla ante `rgb(`/`rgba(`/`hsla(`, `0x…` de 6/8 dígitos, `px(<número>)`, `rems(<número>)` y tamaños/espaciados numéricos en `.text_size/.gap/.p*/.m*/.rounded*/.border*`; lista de excepciones `theme-allow.txt` con motivo. En esta story el test se añade en modo «informe» (cuenta los 43 literales) y pasa a bloqueante en la 23.
- `agm-ui::theme`: conversión a tipos GPUI y tema activo como global (`cx.theme()`), sin cambiar aún ninguna pantalla.
- Integración en `scripts/check.sh` y CI.
**No incluye:** fuentes y `syntect` (22), aplicar el tema a pantallas (23), tema claro (fuera de v1, S32b).
**Criterios de aceptación**
- Given `cargo test -p agm-theme`, When corre, Then pasa el test de contraste (todos los pares ≥ mínimo) y falla si se añade un `fg` sin par declarado (probado con un token de prueba).
- Given beige `#D9A07A` sobre blanco, Then NO figura como par de texto (≈ 2,3:1) y el test lo impide.
- Given `no_literals` en modo informe, Then lista exactamente los literales actuales de `agm-ui`/`agm-app` (≈ 43) y cada excepción de `theme-allow.txt` tiene motivo.
- Given `cargo tree -p agm-theme`, Then no hay dependencias.
**Cómo verificar:** `cargo test -p agm-theme`; `scripts/check.sh`; revisión de `PAIRS` por QA.
**Notas de arquitectura:** §8.1 (forma del tema, NFR-8, NFR-9), R12.
