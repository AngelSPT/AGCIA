<#
 idle.ps1 - CPU media del árbol de procesos de un candidato durante N minutos (por defecto 5) en reposo.
 Misma selección de candidato que ram.ps1 (-Exe | -Name | -RootPid | -NewProcName). Muestrea el tiempo de CPU
 (GetProcessTimes kernel+user) del árbol cada 1 s; samples = % de CPU en ventanas de 10 s, en % de UN núcleo lógico
 (100 % = un núcleo entero). Extras: mean_pct_core, mean_pct_system (sobre los núcleos lógicos), cpu_seconds_total.
 No incluye vmmem (WSL) - mismo coste para todos los candidatos; se reporta CPU de vmmem aparte (informativo).
 Salida: <Candidate>-<Route>-idle[-<Variant>].json
#>
param(
  [string]$Exe, [string[]]$ArgList = @(), [string]$Name, [int]$RootPid = 0, [string]$NewProcName = '',
  [string]$Candidate = 'cand', [string]$Route = 'a', [string]$Variant = '', [int]$Minutes = 5, [int]$SettleSeconds = 30,
  [string[]]$ExeNames = @(), [switch]$KeepRunning, [string]$OutDir = "$PSScriptRoot\results", [string]$Notes = '')
. "$PSScriptRoot\common.ps1"
Use-TestState   # story 36: LOCALAPPDATA/AGM_STATE_DIR de prueba (nunca el estado real)
$before = @{}; Get-Process | ForEach-Object { $before[$_.Id] = 1 }
$proc = $null; if ($Exe) { $proc = Start-Candidate $Exe $ArgList }
Write-Host "Asentando $SettleSeconds s..."; Start-Sleep -Seconds $SettleSeconds
function Roots { if ($NewProcName) { return @(Get-Process -Name $NewProcName -ErrorAction SilentlyContinue | Where-Object { -not $before.ContainsKey($_.Id) } | ForEach-Object Id) } else { return Resolve-Roots $proc $RootPid $Name } }
$names = @($ExeNames); if ($Exe) { $names += [IO.Path]::GetFileName($Exe) }
$cores = [Environment]::ProcessorCount
$cpu = @{}   # pid -> último CPU s
function Sample-Cpu($tree) {
  # Corregido: la versión anterior (`[math]::Max(0, $c - $cpu[[int]$p.ProcessId])`) devolvía siempre 0 con árboles de varios procesos
  # (CPU en reposo = 0 % en los 4 candidatos, imposible). Ahora la diferencia se calcula con variables explícitas.
  $d = 0.0; $cur = @{}
  foreach ($p in $tree) {
    $c = [W32]::CpuSeconds([uint32]$p.ProcessId); if ($c -lt 0) { continue }
    $id = [int]$p.ProcessId; $cur[$id] = $c
    if ($cpu.ContainsKey($id)) { $dd = [double]$c - [double]$cpu[$id]; if ($dd -gt 0) { $d += $dd } }
  }
  foreach ($k in $cur.Keys) { $cpu[$k] = $cur[$k] }; return $d }
$vm0 = @{}; foreach ($n in 'vmmem','vmmemWSL') { foreach ($p in Get-Process -Name $n -ErrorAction SilentlyContinue) { $vm0[$p.Id] = $p.TotalProcessorTime.TotalSeconds } }
$tree = Get-Tree (Roots) $names; [void](Sample-Cpu $tree)
$sw = [Diagnostics.Stopwatch]::StartNew(); $total = 0.0; $win = 0.0; $winStart = 0.0; $samples = @(); $lastT = 0.0; $tick = 0; $maxProcs = 0
while ($sw.Elapsed.TotalSeconds -lt $Minutes * 60) {
  Start-Sleep -Milliseconds 1000; $tick++
  if ($tick % 10 -eq 0) { $tree = Get-Tree (Roots) $names }
  $maxProcs = [math]::Max($maxProcs, $tree.Count)
  $d = Sample-Cpu $tree; $total += $d; $win += $d
  $t = $sw.Elapsed.TotalSeconds
  if ($t - $winStart -ge 10) { $samples += [math]::Round(100 * $win / ($t - $winStart), 3); $win = 0.0; $winStart = $t }
}
$dur = $sw.Elapsed.TotalSeconds
$vm = [ordered]@{}; foreach ($n in 'vmmem','vmmemWSL') { foreach ($p in Get-Process -Name $n -ErrorAction SilentlyContinue) { if ($vm0.ContainsKey($p.Id)) { $vm["$($p.ProcessName)#$($p.Id)"] = [math]::Round(100 * ($p.TotalProcessorTime.TotalSeconds - $vm0[$p.Id]) / $dur, 3) } } }
$extra = [ordered]@{ variant = $Variant; minutes = $Minutes; mean_pct_core = [math]::Round(100 * $total / $dur, 4); mean_pct_system = [math]::Round(100 * $total / $dur / $cores, 4)
  cpu_seconds_total = [math]::Round($total, 3); logical_cores = $cores; max_process_count = $maxProcs; vmmem_pct_core_informativo = $vm }
$n = "samples = % de un nucleo logico (100 = 1 nucleo) por ventana de 10 s sobre el arbol del candidato, $Minutes min tras $SettleSeconds s de asentamiento. mean_pct_system = media sobre los $cores nucleos logicos (como el Administrador de tareas). No mide GPU ni wakeups. $Notes"
$nm = "$Candidate-$Route-idle" + $(if ($Variant) { "-$Variant" } else { '' }) + '.json'
Write-Result $OutDir $nm $Candidate $Route 'idle' '% core' $samples $n $extra
if (($proc -or $NewProcName) -and -not $KeepRunning) { Stop-Tree (Get-Tree (@($proc.Id | Where-Object { $_ }) + @(Roots)) $names) }
