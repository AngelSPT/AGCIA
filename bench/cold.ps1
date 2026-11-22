<#
 cold.ps1 - NFR-1 en FRIO REAL (story 36): se ejecuta justo DESPUES de reiniciar Windows, con la cache de ficheros vacia.
 Instrucciones para el usuario:
   1. Copiar/sincronizar el repo a Windows (scripts/sync-win.sh bench) y tener compilado el exe (target\release\agcia.exe con
      conpty.dll, OpenConsole.exe y tmux\agm.conf al lado; p. ej. C:\Users\angel\dev\agm\target\release\agcia.exe).
   2. Reiniciar Windows. NO abrir nada (ni WSL, ni el navegador, ni la app): iniciar sesion y, SIN ESPERAR MAS DE ~2 MINUTOS
      tras el arranque, abrir Windows PowerShell y ejecutar:
        powershell -NoProfile -ExecutionPolicy Bypass -File C:\Users\angel\dev\agm\bench\cold.ps1 -Exe C:\Users\angel\dev\agm\target\release\agcia.exe
      (sin mas parametros: no toca el estado real; usa LOCALAPPDATA/AGM_STATE_DIR de prueba y el socket tmux dev36c).
   3. El script mide 1 arranque FRIO (el primero; con WSL parado incluye el arranque de la VM, y el JSON anota si estaba levantada)
      y despues 10 TEMPLADOS en la misma sesion, y escribe bench\results\agm-none-startup-cold-<fecha>.json (cita las cifras y
      el tiempo desde el arranque del sistema en `notes`).
   4. Volver a ejecutar scripts/sync-win.sh bench desde WSL para traer el JSON, y anotar la cifra en la story 36 / PROJECT-STATE.
 Si pasan mas de 10 minutos desde el arranque, el script avisa: la cifra ya no es de frio real.
#>
param([string]$Exe = 'C:\Users\angel\dev\agm\target\release\agcia.exe', [int]$Reps = 10, [string]$Tag = 'cold',
      [string]$OutDir = "$PSScriptRoot\results", [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Exe)) { throw "No existe $Exe" }
. "$PSScriptRoot\common.ps1"
if (-not $Root) { $Root = Join-Path $env:TEMP 'agm-cold-state' }
Remove-Item env:AGM_STATE_DIR -ErrorAction SilentlyContinue   # fuerza el estado de prueba aunque el entorno lo traiga fijado
Use-TestState $Root
$boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
$since = [int]((Get-Date) - $boot).TotalSeconds
Write-Host "Arranque del sistema: $boot  (hace $since s)"
if ($since -gt 600) { Write-Warning "Han pasado $([int]($since/60)) min desde el arranque: la cifra NO es de frio real. Reinicia y ejecuta antes." }
$wslUp = @(Get-Process vmmem, vmmemWSL -ErrorAction SilentlyContinue).Count -gt 0
Write-Host "VM de WSL ya levantada antes de medir: $wslUp"
$note = "story 36: arranque en FRIO REAL tras reinicio de Windows (hace $since s, WSL levantado=$wslUp, $((Get-Date).ToString('s'))). Frio = primer arranque; el resto templado."
$ready = Join-Path $Root 'ready-cold.json'
# El propio startup.ps1 mide 1 frio + N templados; -ColdIdleSeconds 0: el frio es el PRIMER arranque, sin reposo previo.
& "$PSScriptRoot\startup.ps1" -Exe $Exe -ArgList '--cmd','bash','--no-tmux','--socket','dev36c','--ready-file',$ready -ReadyFile $ready `
  -Candidate agm -Route none -Variant "$Tag-$((Get-Date).ToString('yyyyMMdd-HHmm'))" -Reps $Reps -ColdIdleSeconds 0 -OutDir $OutDir -Notes $note
Write-Host "Hecho. JSON en $OutDir (agm-none-startup-$Tag-*.json). Ejecuta scripts/sync-win.sh bench en WSL para traerlo."
