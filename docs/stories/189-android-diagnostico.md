# Historia 189 — Diagnóstico Android y dispositivos

Como desarrollador, quiero comprobar el entorno de la carpeta activa y distinguir los perfiles virtuales de los dispositivos conectados para saber qué me falta antes de compilar.

## Alcance y dependencias

[PRD §9](../prd.md) y [arquitectura §§20.1, 20.2 y 20.4](../architecture.md). Sin historias Android previas. Crear el motor `agm-mobile` sin GPUI con el contrato `diagnose` de §20.1, apoyado en `agm-core` y `agm-git`. Integrarlo en `agm-ui`. El arranque y las tareas Gradle corresponden a la 190.

## Criterios de aceptación

1. **FR-125.** La paleta abre «Android» en un panel desplazable con el tema activo, «Actualizar», cierre y Esc. Sin carpeta, explica cómo abrir una. Con carpeta, muestra la raíz de la pestaña y el entorno. Cerrar libera el foco.
2. **FR-125, S355.** Mostrar archivos Gradle de la raíz, wrapper, JDK y SDK de Windows o de la distribución WSL del proyecto. Comprobar por separado ADB, emulador y aceleración de Windows. Indicar evidencia o ubicación buscada y solución. Un fallo conserva los demás resultados.
3. **FR-126.** Separar AVD por nombre y dispositivos ADB por serie y estado, incluidos `offline` y `unauthorized`. Distinguir lista vacía de error o salida ilegible o truncada. Sin selección automática. Actualizar invalida destinos previos y retira los desconectados.
4. **NFR-11.** Solo abrir o actualizar inicia consultas. Ejecutarlas en segundo plano, agrupar solicitudes repetidas, limitar concurrencia, tiempo y bytes, drenar ambas salidas y recoger el proceso propio al vencer el plazo. Permitir escribir y cambiar de pestaña. Descartar respuestas si cambian sesión, raíz, generación o proyecto visible, incluso al cerrar y reabrir.
5. **FR-125, NFR-11.** Usar herramientas externas verificadas y argumentos separados. Ningún script del proyecto ni perfil de shell se ejecuta. No instalar ni reconfigurar componentes. ADB puede iniciar su servidor habitual.

## Verificación

Simular herramientas en Windows y WSL con rutas con espacios y metacaracteres, scripts testigo, permisos denegados, componentes ausentes, exceso de salida y demora. Cubrir dos series, desconexión, listas vacías y respuestas tardías entre pestañas y al reabrir. Verificar cero exploraciones, procesos y sondeos Android al iniciar AGCIA, abrir carpetas y permanecer en reposo.
