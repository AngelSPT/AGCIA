<#
 dev117-cierre.ps1 (story 117, copia de s83-cierre.ps1 con sockets agm-d117-*) - mediciones (story 37, NFR-1/4/6/7/10) sobre un agcia.exe RELEASE sin ganchos de test.
 Misma metodología que el cierre del MVP (docs/mvp-resultados.md): escenario de 3 proyectos / 10 paneles `claude` de bench\mvp-state.json
 para NFR-1/4/7 y 6 pestañas `claude` para NFR-6 (idle24.ps1). Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba y sockets propios
 (v1m, agm-d117-i): no toca estado ni sockets reales. Anota las condiciones del host (carga, tiempo sin entrada, ventana en primer plano).
   .\cierre37.ps1 -What mvp     -Exe C:\x\agcia.exe          # NFR-7 + escenario (5 reaperturas + kill-server) y DEJA el estado y las 10 sesiones vivas
   .\cierre37.ps1 -What startup -Exe C:\x\agcia.exe          # NFR-1 (10 templados + frío de 5 s) con ese estado
   .\cierre37.ps1 -What ram     -Exe C:\x\agcia.exe          # NFR-4 (60 s de reposo, 10 paneles)
   .\cierre37.ps1 -What idle    -Exe C:\x\agcia.exe -Runs 3  # NFR-6: 6 claude, 5 min, n=3 (idle24.ps1)
   .\cierre37.ps1 -What clean                                # mata el servidor tmux de prueba y borra el estado
#>
param([Parameter(Mandatory)][ValidateSet('mvp','startup','ram','idle','clean')][string]$What, [string]$Exe, [string]$Tag = 'v1',
  [int]$Runs = 3, [int]$Minutes = 5, [string]$Dir = "$env:TEMP\agm-d117-mvp", [string]$Socket = 'agm-d117-m')
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class H37 {
  [StructLayout(LayoutKind.Sequential)] public struct LII { public uint cb; public uint t; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LII p);
  [DllImport("kernel32.dll")] public static extern uint GetTickCount();
  public static double IdleSec() { var l = new LII(); l.cb = 8; GetLastInputInfo(ref l); return (GetTickCount() - l.t) / 1000.0; }
}
'@
$res = "$PSScriptRoot\results"
function Host37 { "host: carga CPU {0:N1} %, sin entrada {1:N0} s, LogonUI={2}" -f (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime, [H37]::IdleSec(), [bool](Get-Process LogonUI -ErrorAction SilentlyContinue) }
function UseDir { $env:AGM_STATE_DIR = $Dir; $env:LOCALAPPDATA = "$Dir\la"; New-Item -ItemType Directory -Force "$Dir\la" | Out-Null }
if ($What -ne 'clean' -and -not $Exe) { throw '-Exe requerido' }
Host37
switch ($What) {
  'mvp' { & "$PSScriptRoot\dev117-mvp.ps1" -Cmd 'env PATH=/tmp/agm-d117/bin:$PATH claude' -Exe $Exe -Reps 5 -Socket $Socket -Dir $Dir -Variant $Tag -OutDir $res -NoCleanup }
  'startup' {
    UseDir
    & "$PSScriptRoot\startup.ps1" -Exe $Exe -ArgList '--ready-file', "$Dir\ready.json" -ReadyFile "$Dir\ready.json" -Candidate agm -Route none -Variant "$Tag-mvp10" -Reps 10 -ColdIdleSeconds 5 -OutDir $res -Notes 'story 37 NFR-1: estado MVP 3 pestanas / 10 paneles claude (bench/mvp-state.json), release sin ganchos'
  }
  'ram' {
    UseDir
    & "$PSScriptRoot\ram.ps1" -Exe $Exe -Candidate agm -Route none -Terminals 10 -Variant "$Tag-mvp10" -SettleSeconds 60 -OutDir $res -Notes 'story 37 NFR-4: estado MVP 3 pestanas / 10 paneles claude, release sin ganchos'
  }
  'idle' { & "$PSScriptRoot\dev117-idle.ps1" -Exe $Exe -Runs $Runs -Tag "$Tag-claude6" -Root "$env:TEMP\agm-d117-idle" -Minutes $Minutes }
  'clean' {
    wsl.exe -d Ubuntu -- bash -c "tmux -L $Socket kill-server 2>/dev/null; tmux -L agm-d117-i kill-server 2>/dev/null; rm -rf /tmp/$Socket /tmp/agm-d117-i" | Out-Null
    Remove-Item $Dir, "$env:TEMP\agm-d117-idle" -Recurse -Force -ErrorAction SilentlyContinue
    'limpio'
  }
}
Host37
