<#
 ram.ps1 - RAM del árbol de procesos de un candidato tras reposo (por defecto 60 s).
 Suma Working Set y Private Working Set (PROCESS_MEMORY_COUNTERS_EX2) de todo el árbol por PPID recursivo
 + msedgewebview2 localizados por --webview-exe-pid / --webview-exe-name / --user-data-dir. vmmem/vmmemWSL aparte.
 Tres formas de elegir el candidato:
   -Exe <ruta> [-ArgList ...]  lanza el exe y lo mide (lo cierra al final salvo -KeepRunning)
   -Name <proceso>             adjunta al proceso más reciente con ese nombre (sin lanzar)
   -RootPid <pid>              adjunta a ese pid
 Con lanzadores (wt.exe) usar -NewProcName WindowsTerminal: raíces = procesos con ese nombre creados tras el lanzamiento.
 -Terminals es solo etiqueta (escenario "ram-<N>"). Salida: <Candidate>-<Route>-ram-<N>[-<Variant>].json
#>
param(
  [string]$Exe, [string[]]$ArgList = @(), [string]$Name, [int]$RootPid = 0, [string]$NewProcName = '',
  [string]$Candidate = 'cand', [string]$Route = 'a', [string]$Variant = '', [int]$Terminals = 6,
  [int]$SettleSeconds = 60, [int]$Snapshots = 5, [int]$SnapshotGapSec = 2, [string[]]$ExeNames = @(),
  [switch]$KeepRunning, [string]$OutDir = "$PSScriptRoot\results", [string]$Notes = '')
. "$PSScriptRoot\common.ps1"
Use-TestState   # story 36: LOCALAPPDATA/AGM_STATE_DIR de prueba (nunca el estado real)
$before = @{}; Get-Process | ForEach-Object { $before[$_.Id] = 1 }
$proc = $null; if ($Exe) { $proc = Start-Candidate $Exe $ArgList }
Write-Host "Reposo $SettleSeconds s..."; Start-Sleep -Seconds $SettleSeconds
function Roots { if ($NewProcName) { return @(Get-Process -Name $NewProcName -ErrorAction SilentlyContinue | Where-Object { -not $before.ContainsKey($_.Id) } | ForEach-Object Id) } else { return Resolve-Roots $proc $RootPid $Name } }
$names = @($ExeNames); if ($Exe) { $names += [IO.Path]::GetFileName($Exe) }
$pws = @(); $ws = @(); $last = $null
for ($i = 0; $i -lt $Snapshots; $i++) {
  $t = Get-Tree (Roots) $names; $m = Get-Mem $t; $pws += $m.pws_mb; $ws += $m.ws_mb; $last = $m
  Write-Host ("snap {0}: procs={1} WS={2:N0} MB  PrivateWS={3:N0} MB" -f $i, $t.Count, $m.ws_mb, $m.pws_mb)
  if ($i -lt $Snapshots - 1) { Start-Sleep -Seconds $SnapshotGapSec }
}
$byName = [ordered]@{}; foreach ($g in ($last.rows | Group-Object name)) { $byName[$g.Name] = [ordered]@{ count = $g.Count; ws_mb = [math]::Round(($g.Group | Measure-Object ws_mb -Sum).Sum, 1); pws_mb = [math]::Round(($g.Group | Measure-Object pws_mb -Sum).Sum, 1) } }
$extra = [ordered]@{ terminals = $Terminals; variant = $Variant; private_ws_mb_p50 = (Get-Pct $pws 50); ws_mb_p50 = (Get-Pct $ws 50); ws_mb_samples = $ws
  process_count = $last.rows.Count; by_process = $byName; vmmem_mb = (Get-Vmmem); settle_seconds = $SettleSeconds }
$n = "samples = Private Working Set (MB) sumado de todo el arbol, $Snapshots instantaneas tras $SettleSeconds s de reposo. ws_mb = Working Set (cuenta paginas compartidas varias veces; Private WS es la cifra de referencia). vmmem/vmmemWSL = VM de WSL, compartida por todos los candidatos, aparte. $Notes"
$sc = "ram-$Terminals"; $nm = "$Candidate-$Route-$sc" + $(if ($Variant) { "-$Variant" } else { '' }) + '.json'
Write-Result $OutDir $nm $Candidate $Route $sc 'MB' $pws $n $extra
if (($proc -or $NewProcName) -and -not $KeepRunning) { Stop-Tree (Get-Tree (@($proc.Id | Where-Object { $_ }) + @(Roots)) $names) }
