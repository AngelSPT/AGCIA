# 24 — Estados vacíos y animación bajo demanda
**Objetivo:** estados vacíos con mensaje y acción clara, y microinteracciones sobrias que no rompen NFR-6.
**Cubre:** FR-22 (estados vacíos, microinteracciones), NFR-6/10, S35.
**Dependencias:** 22, 23. Hito v1-02.
**Alcance — incluye:**
- Estados vacíos: sin proyectos, proyecto sin sesión, helper no instalado (con la acción `scripts/install-helper.sh` indicada), árbol vacío/ilegible.
- `Motion` único (inicio, duración, curva) por elemento; mientras hay una activa la vista pide el siguiente frame (`request_animation_frame`) y al terminar no pide ninguno (el `VSyncProvider` bajo demanda vuelve a dormir). Prohibidos temporizadores periódicos, spinners y pulsos continuos.
- Duraciones ≤ 150 ms y 0 si Windows indica reducir animaciones (`SPI_GETCLIENTAREAANIMATION`, releída en `WM_SETTINGCHANGE`).
**No incluye:** estados del panel global (29).
**Criterios de aceptación**
- Given cada estado vacío, Then muestra mensaje + acción clara y pasa NFR-8 (capturas de los 4 estados).
- Given reposo con animaciones activadas, When mido 60 s, Then no hay frames pedidos ni temporizadores periódicos (contador interno de wakeups ≈ 0) y `idle.ps1` mantiene NFR-6 < 1 % (n = 3).
- Given «reducir animaciones» activado en Windows, Then todas las duraciones valen 0 (test unitario del `Motion`).
- Given un hover/foco, Then la transición dura ≤ 150 ms y termina sin pedir más frames.
**Cómo verificar:** test unitario de `Motion`; `idle.ps1`; capturas de estados vacíos; conmutar la opción de Windows y comprobar.
**Notas de arquitectura:** §8.1 (animación bajo demanda), S35, R8.
