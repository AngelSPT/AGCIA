<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/logo/agcia-logo-fondo-oscuro.svg">
    <img src="brand/logo/agcia-logo-fondo-claro.svg" alt="AGCIA" width="300">
  </picture>
</p>

# AGCIA · Proyectos y agentes de programación en Windows

AGCIA reúne tus proyectos en una ventana de Windows. Cada carpeta tiene su propia pestaña con un explorador de archivos, un editor y terminales de Linux en WSL. Desde el **Panel** puedes ver qué agente sigue trabajando, cuál ha terminado y qué terminal necesita tu permiso.

Por ejemplo, puedes dejar a Codex revisando un cambio en un proyecto, ejecutar pruebas en otro y volver a la terminal que pide aprobación con un clic. También puedes usar AGCIA solo con Bash.

[Instalación](#instalación) · [Primer proyecto](#primer-proyecto) · [Agentes](#conectar-agentes) · [Comando agcia](#abrir-desde-la-terminal) · [Atajos](#atajos) · [Solución de problemas](#solución-de-problemas) · [Manual completo](docs/manual-usuario.md)

![Proyecto de ejemplo en AGCIA con el árbol de archivos, una terminal Bash y el tema Tierra](docs/qa/184/tierra.png)

## Qué puedes hacer

- **Trabajar en varios proyectos.** Abre carpetas de Windows o de WSL, divide la terminal en filas o columnas y guarda distribuciones para reutilizarlas.
- **Retomar el trabajo.** Las terminales se ejecutan en un servidor de tmux propio. Puedes cerrar la ventana y volver a conectarte mientras las sesiones sigan vivas.
- **Editar código.** AGCIA detecta la sintaxis y propone nombres del código, palabras clave y sugerencias de frameworks. Pulsa `Ctrl+Espacio` para [autocompletar](docs/manual-usuario.md#autocompletar-código) y `Tab` para aceptar. Puedes elegir entre [nueve temas](docs/manual-usuario.md#temas) y [comparar las cuatro paletas musicales](docs/qa/187.md#capturas-de-windows).
- **Revisar cambios.** Busca en todo el proyecto, abre una ruta de la terminal con `Ctrl+clic`, compara ediciones externas y revisa las diferencias de Git antes de hacer un commit.
- **Desarrollar para Android.** Abre la paleta con `Ctrl+Shift+P` y busca [Android](docs/manual-usuario.md#desarrollo-android). Gestiona perfiles AVD, controla el emulador, compila e instala APK por variante, consulta Logcat y depura Kotlin o Java. La vista previa de Compose usa la [actividad oficial de AndroidX](https://github.com/androidx/androidx/blob/androidx-main/compose/ui/ui-tooling/src/androidMain/kotlin/androidx/compose/ui/tooling/PreviewActivity.android.kt) en un emulador. Las herramientas Android son opcionales y se consultan a petición.
- **Coordinar agentes.** Consulta el historial, reanuda conversaciones compatibles y envía instrucciones a varias sesiones. Las colas y los datos de uso dependen de la integración de cada agente.
- **Conectar el teléfono.** En **Archivo → AGCIA Remote**, [Espacio de trabajo](docs/agcia-remote.md#espacio-de-trabajo-203) comparte el catálogo de proyectos, la lectura de archivos, la apertura de recientes y favoritos y las terminales existentes. Usa Tailscale, QR y permisos separados. El vínculo permanece hasta que lo revoques. El acceso se inicia apagado. El lado Desktop requiere la [nueva APK v2](AGCIA-REMOTE-ANDROID-203.md), pendiente de implementación en Mobile.
- **Piloto temporal de Codex.** En este modo Desktop 198 permite [recordar el teléfono](docs/manual-usuario.md#volver-sin-escanear-otro-qr) hasta ocho horas y seguir el estado de un turno hasta dos horas. Requiere consentimiento en ambos equipos y una APK compatible. La APK 0.3.0 conserva el vínculo temporal de cinco minutos.

<details>
<summary>Ver el editor de Markdown con vista previa en paralelo</summary>

![Edición de un README y su vista previa en AGCIA con el tema Arcilla](docs/qa/182/split.png)

</details>

## Instalación

La configuración probada es **Windows 11 x64, WSL 2, Ubuntu 24.04 y tmux 3.4**. La interfaz se ejecuta en Windows. Bash, tmux y los agentes se ejecutan dentro de la distribución de Linux.

| Qué tienes | Qué pasos seguir |
| --- | --- |
| Un clon de Git o el ZIP de **Code → Download ZIP** | Sigue los pasos 1 a 5 para compilar e instalar desde el código fuente. |
| Un paquete de Windows que ya contiene `agcia.exe` | Completa el paso 1 y despliega **Ya tengo un paquete compilado para Windows**. Puedes omitir los pasos 2 a 5. |

### 1. Preparar WSL y tmux

**PowerShell** · Comprueba qué distribuciones tienes y qué versión de WSL usan.

```powershell
wsl --list --verbose
```

Si aún no tienes WSL y Ubuntu, abre PowerShell como administrador y ejecuta lo siguiente. Reinicia Windows si lo solicita. Abre Ubuntu y crea tu usuario de Linux.

```powershell
wsl --install -d Ubuntu
```

Comprueba con `wsl --list --verbose` que Ubuntu figure en la versión `2`. Consulta la [guía de instalación de WSL](https://learn.microsoft.com/es-es/windows/wsl/install) si necesitas habilitar la virtualización o completar la instalación.

**Ubuntu en WSL** · Instala tmux para las terminales, Git para el control de versiones y ripgrep para las búsquedas.

```bash
sudo apt update
sudo apt install -y tmux git ripgrep
tmux -V
```

AGCIA busca una distribución llamada `Ubuntu`. Si la tuya se llama, por ejemplo, `Ubuntu-24.04`, al abrir AGCIA por primera vez usa el nombre exacto de la lista en **Archivo → Ajustes → Arranque y WSL** y reinicia la aplicación.

<details>
<summary><strong>Ya tengo un paquete compilado para Windows</strong></summary>

Cierra AGCIA si está abierta. En el Explorador de Windows, abre `%LOCALAPPDATA%` y crea las subcarpetas `Programs\AGCIA` si faltan. Extrae allí el contenido del paquete con esta estructura.

```text
AGCIA/
├── agcia.exe
├── conpty.dll
├── OpenConsole.exe
├── THIRD-PARTY-LICENSES
├── THIRD-PARTY-LICENSES.txt
└── tmux/
    ├── agm.conf
    └── agm-session
```

El ejecutable incluye el componente de Linux. Puedes pasar directamente a [Primer proyecto](#primer-proyecto).

</details>

### 2. Instalar las herramientas de compilación

Para compilar desde el código fuente necesitas Rust estable en **ambos sistemas**. El proyecto declara Rust 1.89 como mínimo. La primera compilación descarga dependencias y puede tardar varios minutos.

**Windows**

1. Instala las [herramientas de compilación de C++ de Microsoft](https://learn.microsoft.com/es-es/windows/dev-environment/rust/setup) con la carga **Desarrollo de escritorio con C++**, MSVC para x64 y el SDK de Windows.
2. Instala [Rust mediante rustup](https://rust-lang.org/es/tools/install/) para Windows x64 y elige la cadena de herramientas MSVC.
3. Abre una nueva ventana de PowerShell. Ejecuta `rustc -Vv` y comprueba que el campo `host` sea `x86_64-pc-windows-msvc`.

Si vas a revisar repositorios en carpetas de Windows, comprueba también que `git --version` funcione en PowerShell.

**Ubuntu en WSL**

```bash
sudo apt install -y build-essential curl ca-certificates python3 rsync
```

Si aún no tienes Rust en Ubuntu, ejecuta el [instalador oficial de Rust](https://rust-lang.org/es/tools/install/) y acepta la configuración predeterminada.

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

### 3. Preparar el código en Ubuntu

Copia la URL HTTPS desde el botón **Code** de este repositorio. En Ubuntu, pega este bloque e introduce la URL cuando se solicite. Si ya tienes el código, entra en la carpeta que contiene `Cargo.toml` y omite el bloque.

```bash
{
    read -r -p "URL HTTPS del repositorio de AGCIA: " repo
    git clone "$repo" "$HOME/agcia" && cd "$HOME/agcia"
}
```

Descarga el par de archivos de ConPTY desde NuGet y prepara `agm-helper`, el componente que permite a la aplicación de Windows acceder a los proyectos y sesiones de WSL.

```bash
bash scripts/fetch-conpty.sh
bash scripts/embed-helper.sh
./crates/agm-app/assets/helper/agm-helper --version
```

El último comando debe imprimir la versión del ayudante. El script usa el destino Linux `musl` si están instalados el destino de Rust y su compilador C. Para preparar un paquete estático en Ubuntu instala `musl-tools` y ejecuta `rustup target add x86_64-unknown-linux-musl` antes de compilar. Si faltan, se usa `gnu` y la distribución de destino debe tener una versión compatible de glibc.

### 4. Compilar en Windows

**Ubuntu en WSL** · Desde la raíz del repositorio, copia los archivos necesarios a una carpeta nueva del disco de Windows. Al terminar aparecerá una ruta como `C:\Users\…\AppData\Local\agcia-build.XXXXXXXX`. Cópiala.

```bash
(
    set -euo pipefail
    local_win=$(cd /mnt/c && cmd.exe /d /c 'echo %LOCALAPPDATA%' | tr -d '\r')
    destino=$(mktemp -d "$(wslpath -u "$local_win")/agcia-build.XXXXXXXX")
    rsync -a --exclude target Cargo.toml Cargo.lock rust-toolchain.toml \
        THIRD-PARTY-LICENSES crates vendor brand tmux "$destino/"
    mkdir "$destino/docs"
    cp docs/manual-usuario.md "$destino/docs/"
    wslpath -w "$destino"
)
```

**PowerShell** · Ejecuta las líneas una por una. Pega la ruta cuando se solicite, sin comillas. El segundo comando compila la aplicación con las versiones fijadas en `Cargo.lock`.

```powershell
Set-Location -LiteralPath (Read-Host 'Carpeta de compilación de Windows')
cargo build --release --locked -p agm-app
```

Continúa cuando Cargo indique `Finished` y exista `target\release\agcia.exe`. Si falla, consulta [Solución de problemas](#solución-de-problemas).

### 5. Instalar para tu usuario

Cierra AGCIA si ya está abierta. **En la misma ventana de PowerShell**, copia el ejecutable, los componentes de consola y la configuración de tmux. El bloque reemplaza los archivos de programa de una instalación anterior y conserva tus ajustes.

```powershell
$ErrorActionPreference = 'Stop'
$app = Join-Path $env:LOCALAPPDATA 'Programs\AGCIA'
New-Item -ItemType Directory -Force -Path "$app\tmux" | Out-Null
$archivos = @(
    '.\target\release\agcia.exe'
    '.\vendor\conpty\conpty.dll'
    '.\vendor\conpty\OpenConsole.exe'
    '.\THIRD-PARTY-LICENSES'
    '.\crates\agm-app\assets\fonts\THIRD-PARTY-LICENSES.txt'
)
Copy-Item -Path $archivos -Destination $app -Force
Copy-Item -Path .\tmux\agm.conf, .\tmux\agm-session -Destination "$app\tmux" -Force
& "$app\agcia.exe" --version | Out-Host
```

Cuando compruebes que la aplicación instalada funciona, puedes borrar la carpeta temporal `agcia-build.XXXXXXXX` que creaste en el paso 4. Conserva el clon para futuras actualizaciones.

## Primer proyecto

1. Pulsa `Win+R`, escribe `%LOCALAPPDATA%\Programs\AGCIA\agcia.exe` y pulsa Intro. Puedes anclar la aplicación a la barra de tareas.
2. Si aparece el aviso del ayudante de WSL, pulsa **Instalar** o **Actualizar**. También está en **Ayuda → Actualizar helper de WSL**. AGCIA instalará el componente incluido en `~/.local/bin/agm-helper` dentro de tu distribución.
3. Pulsa `Ctrl+Shift+T` y elige una carpeta. Puedes usar una ruta de Windows como `C:\Proyectos\mi-app` o de WSL como `\\wsl.localhost\Ubuntu\home\tu-usuario\mi-app`.
4. En la terminal del proyecto, ejecuta `pwd`. Comprueba que apunta a la carpeta elegida. Las rutas de `C:\` aparecen en Linux bajo `/mnt/c/`.
5. Abre un archivo desde el árbol y pulsa `Ctrl+Shift+D` para abrir una segunda terminal. Si quieres comprobar la reconexión, ejecuta `echo $$`, cierra la **ventana** y vuelve a abrir AGCIA. En la misma terminal deberías ver el mismo identificador al repetir el comando.

> [!IMPORTANT]
> **Cerrar una pestaña con `Ctrl+Shift+W` termina sus terminales.** Usa `Ctrl+Shift+K` para quitarla de la ventana y conservar sus sesiones en tmux. Reiniciar Windows o detener WSL interrumpe los procesos. Si hay un identificador de conversación disponible, AGCIA intenta [recuperar la conversación](docs/manual-usuario.md#persistencia-y-reenganche).

## Conectar agentes

Instala e inicia sesión en los agentes que quieras utilizar **dentro de la misma distribución de WSL**. Comprueba primero que su comando funciona en una terminal de AGCIA. Cada proveedor gestiona sus propias credenciales y condiciones de uso.

| Agente | Comando en WSL | Cómo abrirlo en AGCIA |
| --- | --- | --- |
| Claude Code | `claude` | **Abrir Claude aquí** o `Ctrl+Shift+L` |
| Codex CLI | `codex` | **Abrir Codex aquí** |
| Antigravity | `agy` | **Abrir Antigravity aquí** |
| OpenCode | `opencode` | **Abrir OpenCode aquí** |
| Gemini CLI | `gemini` | Escribe el comando en una terminal |

Busca las acciones en la paleta con `Ctrl+Shift+P`. Para recibir eventos de los agentes y habilitar las colas compatibles, elige **Ayuda → Instalar hooks**. Esta integración es opcional. Modifica la configuración de los proveedores y guarda una copia `.agm-bak` de los archivos existentes que cambia. Consulta los [archivos afectados](docs/manual-usuario.md#panel-de-sesiones-y-permisos) antes de activarla.

En **Ayuda**, elige **Diagnóstico: estado de los agentes** y pulsa `F5` para comprobar las integraciones. Sin hooks, el Panel puede detectar procesos en primer plano, pero dispone de menos información.

**En Codex CLI**, el Panel reconoce el diálogo de aprobación de comandos y el resumen de fin de turno `Worked for …` incluso sin `notify`. La detección visual se ha probado con Codex CLI 0.179.0 y depende del formato de la terminal. Haz clic en **Esperando permiso** para revisar el comando y responder en Codex. Un fin de turno detectado visualmente no habilita por sí solo el envío de la cola.

En **Panel → Monitor de agentes** (tecla `M` desde el Panel) puedes ver juntas las terminales activas de IA de todos los proyectos abiertos. Haz clic en una para escribir sin salir del mosaico. El ojo oculta la terminal y **Terminales** abre la lista para recuperarla. Usa el botón **Panel** para volver.

## Abrir desde la terminal

**PowerShell o CMD** · Añade `%LOCALAPPDATA%\Programs\AGCIA` a la variable `Path` de tu usuario desde **Editar las variables de entorno de esta cuenta**. Abre una terminal nueva para usar `agcia` por nombre.

**Ubuntu en WSL** · Desde la raíz del clon, instala el lanzador. Este convierte las rutas de Linux para la aplicación de Windows.

```bash
install -Dm755 scripts/agcia "$HOME/.local/bin/agcia"
export PATH="$HOME/.local/bin:$PATH"
agcia --version
```

Si `~/.local/bin` todavía no está en tu `PATH` al abrir otra terminal, añade la línea `export` anterior a `~/.bashrc`.

Desde un proyecto puedes ejecutar estos ejemplos en cualquiera de los dos sistemas.

```text
agcia .
agcia README.md
agcia "docs/guía de inicio.md"
```

Las rutas deben existir. Si AGCIA está abierta, la petición llega a la ventana actual. Para un archivo, AGCIA usa el proyecto abierto más cercano que lo contiene o abre su carpeta padre.

## Atajos

| Acción | Teclas |
| --- | --- |
| Abrir una carpeta | `Ctrl+Shift+T` |
| Abrir la paleta de comandos | `Ctrl+Shift+P` |
| Dividir terminales en columnas o filas | `Ctrl+Shift+D` / `Ctrl+Shift+E` |
| Maximizar o restaurar la terminal activa | `Ctrl+Shift+M` |
| Recuperar una terminal desconectada | `Ctrl+Shift+R` |
| Buscar en el historial de la terminal o, fuera de ella, en el proyecto | `Ctrl+Shift+F` |
| Abrir el historial de conversaciones | `Ctrl+Shift+A` |
| Enviar instrucciones a varias sesiones | `Ctrl+Shift+Q` |
| Consultar el uso de IA y el trabajo por proyecto | `Ctrl+Shift+U` |

El [manual de usuario](docs/manual-usuario.md) incluye la [lista de atajos](docs/manual-usuario.md#guía-de-atajos), el [editor](docs/manual-usuario.md#visor-y-editor) y la [revisión de cambios Git](docs/manual-usuario.md#revisar-los-cambios-git-del-proyecto). También puedes leerlo sin conexión desde **Ayuda → Manual de usuario**.

## Configuración y datos

Abre **Archivo → Ajustes** para cambiar el tema, los atajos, la distribución de WSL o las opciones del editor. Los cambios se guardan automáticamente.

| Ubicación | Contenido |
| --- | --- |
| `%LOCALAPPDATA%\Programs\AGCIA` | Archivos de la aplicación |
| `%APPDATA%\agm` | Configuración, proyectos, plantillas, permisos de tareas y colas de instrucciones |
| `%LOCALAPPDATA%\agm\logs\agm.log` | Registro de diagnóstico |
| `~/.local/bin/agm-helper` en WSL | Ayudante de Linux |
| `~/.local/bin/agcia` en WSL | Lanzador opcional |

Si prefieres editar `%APPDATA%\agm\config.toml`, cierra AGCIA y ajusta las claves existentes sin repetirlas. Este ejemplo activa el tema Tierra y la confirmación al pegar varias líneas.

```toml
theme = "earth"
paste_confirm = true
```

La [guía de configuración](docs/manual-usuario.md#configuración) explica las demás opciones. Antes de compartir registros o archivos de estado, revisa las rutas, los nombres de proyectos y el contenido de las colas. Los agentes pueden enviar información al proveedor que hayas configurado.

## Actualizar o desinstalar

**Para actualizar**, cierra AGCIA y sigue la ruta que usaste para instalarla.

- **Desde Git**, ejecuta `git pull --ff-only` en el clon de Ubuntu. Repite los pasos 3 a 5 desde la descarga de ConPTY, sin volver a clonar. Si cambió la versión de [ConPTY](vendor/conpty/Microsoft.Windows.Console.ConPTY.nuspec), usa `bash scripts/fetch-conpty.sh --force` en el paso 3. Vuelve a instalar el lanzador si lo usas.
- **Desde un paquete compilado**, reemplaza el conjunto completo de archivos del programa.

En ambos casos, abre AGCIA y selecciona **Ayuda → Actualizar helper de WSL**.

**Desinstalar.** Si activaste los hooks, retíralos antes de eliminar el ayudante. En Ubuntu ejecuta `~/.local/bin/agm-helper uninstall-hooks --all`. Guarda tu trabajo, termina las sesiones que ya no necesites y cierra AGCIA. Para retirar el registro de notificaciones, ejecuta en PowerShell `& "$env:LOCALAPPDATA\Programs\AGCIA\agcia.exe" --uninstall-notifications`.

Después puedes eliminar la carpeta del programa y los archivos `agm-helper` y `agcia` que instalaste en `~/.local/bin`. Quita la entrada de `Path` si la añadiste. Conserva `%APPDATA%\agm` si quieres mantener tus ajustes y colas.

## Solución de problemas

| Síntoma | Qué comprobar |
| --- | --- |
| La terminal no abre o la distribución no se encuentra | Comprueba `wsl --list --verbose` en PowerShell y `tmux -V` en Ubuntu. Revisa la distribución en Ajustes y reinicia AGCIA. |
| No aparecen archivos de WSL o faltan funciones | Usa **Ayuda → Actualizar helper de WSL**. Comprueba `~/.local/bin/agm-helper --version` en Ubuntu. |
| Falta `conpty.dll` u `OpenConsole.exe` | Los dos archivos deben estar junto a `agcia.exe`. Vuelve a copiar ambos desde `vendor/conpty`. |
| Cargo indica que falta el helper embebido | Ejecuta `bash scripts/embed-helper.sh` en Ubuntu y vuelve a copiar los archivos del paso 4 antes de compilar en Windows. |
| No se encuentra `link.exe`, `rc.exe` o `fxc.exe` | Revisa MSVC y el SDK de Windows en Visual Studio Installer. Confirma que compilas en PowerShell con Rust para Windows x64 MSVC. |
| El Panel muestra «sin hooks» o la cola está desactivada | Revisa el diagnóstico, instala los hooks del agente y abre una nueva sesión. Si Codex ya tiene un `notify` propio, AGCIA lo conserva. |
| Codex terminó y el proyecto sigue trabajando | Revisa si queda otra sesión activa. Si faltan los eventos del agente, comprueba que su terminal muestre el resumen de fin y el cuadro de entrada. |

Para informar de un problema, incluye los pasos para reproducirlo, el resultado esperado y el observado. Puedes copiar la información del diagnóstico con `Ctrl+C`. Consulta también la [sección de problemas del manual](docs/manual-usuario.md#solución-de-problemas).

## Desarrollo y licencias

AGCIA está escrita en Rust. [`agm-app`](crates/agm-app) inicia la aplicación de Windows, [`agm-ui`](crates/agm-ui) implementa la interfaz con GPUI, [`agm-core`](crates/agm-core) gestiona proyectos y sesiones, y [`agm-helper`](crates/agm-helper) ejecuta las operaciones en WSL. El [documento de arquitectura](docs/architecture.md) describe la comunicación entre componentes.

<details>
<summary>Preparar un ZIP para GitHub Releases</summary>

Tras el paso 5, cierra AGCIA si la abriste y ejecuta este bloque en PowerShell desde la carpeta de compilación. El ZIP incluye los mismos archivos de programa que la instalación. Se genera en la carpeta actual. Guárdalo fuera de ella antes de eliminar los archivos de compilación.

```powershell
$paquete = Join-Path $PWD 'AGCIA-windows-x64.zip'
$app = Join-Path $env:LOCALAPPDATA 'Programs\AGCIA'
$contenido = @(
    "$app\agcia.exe"
    "$app\conpty.dll"
    "$app\OpenConsole.exe"
    "$app\THIRD-PARTY-LICENSES"
    "$app\THIRD-PARTY-LICENSES.txt"
    "$app\tmux"
)
Compress-Archive -LiteralPath $contenido -DestinationPath $paquete
Get-FileHash -LiteralPath $paquete -Algorithm SHA256
```

Al crear una versión en GitHub, adjunta el ZIP e incluye su SHA-256 en las notas para que los usuarios puedan verificar la descarga.

</details>

El [manifiesto de Cargo](Cargo.toml) declara la licencia MIT. Consulta los [avisos de terceros](THIRD-PARTY-LICENSES), las [licencias de las fuentes](crates/agm-app/assets/fonts/THIRD-PARTY-LICENSES.txt) y las [modificaciones de GPUI para Windows](vendor/README.md). También puedes ejecutar `agcia --licenses`.
