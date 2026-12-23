# 198 · Volver a Codex y seguir un turno largo

Como operador quiero dejar el PC preparado para volver a mi proyecto desde el teléfono, aunque venza la sesión interactiva.

Referencias al [PRD §17](../prd.md), la [arquitectura §28](../architecture.md) y el [encargo de integración móvil](../../AGCIA-REMOTE-ANDROID-198.md).

1. **FR-145.** Elegir en Desktop si se permite recordar un Android. Sin aceptación firmada del móvil se conserva el piloto temporal. Comprobar el alcance, la duración y el olvido sin red.
2. **FR-146.** Recuperar una sesión de cinco minutos desde una inscripción vigente. Probar que el desafío de un uso no permite cambiar el proyecto, la clave o los permisos. Mantener el hilo si la instancia sigue abierta.
3. **FR-147.** Con autorización interactiva conceder a otra clave el estado de un único turno. Probar con tiempo controlado el vencimiento, la retirada, el aislamiento y la continuidad tras caducar la sesión.
4. **NFR-19.** Comprobar reinicio sin activación automática, revocación, almacenamiento privado, compatibilidad con 197 y pruebas locales con datos sintéticos. Documentar el perfil para el agente Android.
