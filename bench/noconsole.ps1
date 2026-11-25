<#
 noconsole.ps1 - FR-32 (S65, story 39): cuenta las ventanas de consola (conhost/OpenConsole/Windows Terminal/wsl.exe) que aparecen
 mientras corre agcia. Arranca la app AISLADA (estado, socket tmux y helper propios; nunca el estado real) y muestrea cada ~25 ms
 las ventanas visibles de nivel superior durante -Seconds (30 por defecto). Cuenta como "consola" una ventana NUEVA (no presente
 antes del arranque, distinta de la de la app) de clase ConsoleWindowClass / CASCADIA_HOSTING_WINDOW_CLASS, o cuyo proceso sea
 wsl/conhost/OpenConsole/cmd/git/taskkill/wslhost. Resultado esperado: 0.
 Escenarios (-Scenario):
   cold        arranque en frío (mata el servidor tmux y el helper aislados antes).
   killhelper  como cold y, a los 8 s, mata el helper aislado (reenganche del helper) y espera.
   (wsl --shutdown NO se automatiza: mataría las sesiones WSL de todo el equipo; se hace a mano mirando la pantalla.)
 Uso: noconsole.ps1 -Exe C:\...\agcia.exe -HelperBin /tmp/dev39/agm-helper [-Seconds 30] [-Scenario cold|killhelper] [-Out C:\...\noconsole.json]
 Sale con código 1 si cuenta alguna ventana de consola.
#>
param(
  [Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$HelperBin,
  [int]$Seconds = 30, [ValidateSet('cold', 'killhelper')][string]$Scenario = 'cold',
  [string]$Cwd = '/tmp', [string]$Out = '', [string]$Distro = 'Ubuntu',
  [string]$Root = (Join-Path $env:USERPROFILE 'dev\dev39-in'), [string]$SockName = 'dev39t')  # S66: -Root/-SockName para no chocar con otras copias
. "$PSScriptRoot\common.ps1"
$Dir = $Root; $Sock = $SockName
$bad = 'wsl|wslhost|conhost|OpenConsole|cmd|git|taskkill|WindowsTerminal'
$badClass = 'ConsoleWindowClass|CASCADIA_HOSTING_WINDOW_CLASS'

if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO: las ventanas no se ven' }
Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state", "$Dir\local" -Force | Out-Null
# `origen` = quién lanzó el wsl.exe dueño de la ventana (ppid): 'app' y 'desconocido' (proceso ya muerto) cuentan; 'script'/'otro' (otros procesos del equipo) se informan aparte.
# Los wsl.exe de ESTE script se lanzan con CreateNoWindow: si no, abrirían su propia consola (powershell sin consola) y se confundirían con las de la app.
function Wsl-Quiet([string[]]$a) {
  $psi = New-Object Diagnostics.ProcessStartInfo; $psi.FileName = 'wsl.exe'; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
  $psi.Arguments = ($a | ForEach-Object { if ($_ -match '[\s"^]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ } }) -join ' '  # QA39 D1: wsl.exe NO trata como opcion un "-d" entrecomillado
  $pr = [Diagnostics.Process]::Start($psi); [void]$pr.StandardOutput.ReadToEnd(); [void]$pr.StandardError.ReadToEnd(); [void]$pr.WaitForExit(15000); $pr.ExitCode
}
# Mata el helper aislado: patrón anclado al INICIO de la línea de órdenes (`^ruta`), así no casa con la shell que lleva la ruta como argumento.
function Kill-Helper { [void](Wsl-Quiet @('-d', $Distro, '--exec', '/usr/bin/pkill', '-f', "^$HelperBin --stdio")) }
function Kill-Tmux { [void](Wsl-Quiet @('-d', $Distro, '--exec', '/usr/bin/tmux', '-L', $Sock, 'kill-server')) }
Kill-Tmux; Kill-Helper
$env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_HELPER_BIN = $HelperBin

function Snap { $s = @{}; foreach ($w in [W32]::Windows()) { $f = $w.Split('|'); $s[$f[0]] = $f }; $s }
$before = Snap
$p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', $Cwd, '--socket', $Sock, '--session', "$SockName-0") -PassThru
$procs = @{}; $seen = @{}; $sw = [Diagnostics.Stopwatch]::StartNew(); $killed = $false; $appWin = $null
try {
  while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
    if ($Scenario -eq 'killhelper' -and -not $killed -and $sw.Elapsed.TotalSeconds -ge 8) {
      Kill-Helper; $killed = $true
    }
    foreach ($c in Get-CimInstance Win32_Process -Filter "Name='wsl.exe'" -ErrorAction SilentlyContinue) { if (-not $procs.ContainsKey([int]$c.ProcessId)) { $procs[[int]$c.ProcessId] = @{ ppid = [int]$c.ParentProcessId; cmd = $c.CommandLine } } }
    foreach ($w in [W32]::Windows()) {
      $f = $w.Split('|'); if ($before.ContainsKey($f[0]) -or $seen.ContainsKey($f[0])) { continue }
      $wpid = [int]$f[1]
      if ($wpid -eq $p.Id) { $appWin = $f; continue }
      $name = (Get-Process -Id $wpid -ErrorAction SilentlyContinue).ProcessName
      if ($f[2] -match $badClass -or $name -match "^($bad)$") {
        $r = $procs[$wpid]; $own = if (-not $r) { 'desconocido' } elseif ($r.ppid -eq $p.Id) { 'app' } elseif ($r.ppid -eq $PID) { 'script' } else { "otro(ppid=$($r.ppid))" }
        $seen[$f[0]] = [pscustomobject]@{ t = [math]::Round($sw.Elapsed.TotalSeconds, 2); hwnd = $f[0]; pid = $wpid; proc = $name; cls = $f[2]; title = $f[3]; origen = $own; cmd = $r.cmd }
      }
    }
    Start-Sleep -Milliseconds 25
  }
} finally {
  try { Stop-Tree (Get-Tree @($p.Id) @()) } catch {}
  Kill-Tmux; Kill-Helper
  Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue
}
$mine = @($seen.Values | Where-Object { $_.origen -eq 'app' -or $_.origen -eq 'desconocido' })
$res = [ordered]@{ scenario = $Scenario; seconds = $Seconds; app_window_seen = [bool]$appWin; helper_killed = $killed; helper_lanzamientos_por_la_app = @($procs.Values | Where-Object { $_.ppid -eq $p.Id -and $_.cmd -match 'agm-helper' }).Count
  wsl_exe_hijos_de_la_app = @($procs.Values | Where-Object { $_.ppid -eq $p.Id }).Count; wsl_hijos_cmd = @($procs.Values | Where-Object { $_.ppid -eq $p.Id } | ForEach-Object { $_.cmd })
  console_windows = $mine.Count; ajenas_a_la_app = @($seen.Values | Where-Object { $_.origen -ne 'app' -and $_.origen -ne 'desconocido' }).Count; windows = @($seen.Values) }
Write-Host ($res | ConvertTo-Json -Depth 5)
if ($Out) { ($res | ConvertTo-Json -Depth 5) | Set-Content -Encoding UTF8 $Out }
if ($mine.Count -gt 0) { exit 1 }
