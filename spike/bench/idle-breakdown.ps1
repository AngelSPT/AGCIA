<#
 idle-breakdown.ps1 - CPU en reposo POR PROCESO del árbol de un candidato (diagnóstico de idle.ps1).
 Lanza el exe con AGM_STATS/AGM_LOG, asienta, mide N segundos y muestra CPU (% de un núcleo) por nombre de proceso.
 Uso: .\idle-breakdown.ps1 -Exe C:\...\spike-gpui.exe -ArgList 'a','b' -Seconds 60 -Log C:\tmp\idle.log
#>
param([Parameter(Mandatory)][string]$Exe, [string[]]$ArgList = @(), [int]$Seconds = 60, [int]$SettleSeconds = 30, [string]$Log = 'C:\Users\angel\dev\idle.log', [string]$Out = '')
. "$PSScriptRoot\common.ps1"
Remove-Item $Log -ErrorAction SilentlyContinue
$env:AGM_STATS = '1'; $env:AGM_LOG = $Log
$proc = Start-Candidate $Exe $ArgList
Start-Sleep -Seconds $SettleSeconds
$names = @([IO.Path]::GetFileName($Exe))
$tree = Get-Tree (Resolve-Roots $proc 0 '') $names
$c0 = @{}; foreach ($p in $tree) { $c0[[int]$p.ProcessId] = [W32]::CpuSeconds([uint32]$p.ProcessId) }
$s0 = (Get-Content $Log -ErrorAction SilentlyContinue | Where-Object { $_ -like 'stats*' } | Select-Object -Last 1)
Start-Sleep -Seconds $Seconds
$by = @{}
foreach ($p in $tree) { $id = [int]$p.ProcessId; $c = [W32]::CpuSeconds([uint32]$p.ProcessId); if ($c -lt 0 -or -not $c0.ContainsKey($id)) { continue }
  $n = $p.Name; if (-not $by.ContainsKey($n)) { $by[$n] = @(0.0, 0) }; $by[$n][0] += ($c - $c0[$id]); $by[$n][1]++ }
$tot = 0.0
$res = foreach ($k in $by.Keys) { $pct = 100 * $by[$k][0] / $Seconds; $tot += $pct; "{0,-24} procs={1,-3} {2,7:N3} % núcleo" -f $k, $by[$k][1], $pct }
$res | Sort-Object
"TOTAL {0:N3} % de un núcleo en {1} s" -f $tot, $Seconds
$s1 = (Get-Content $Log -ErrorAction SilentlyContinue | Where-Object { $_ -like 'stats*' } | Select-Object -Last 1)
"stats inicio: $s0"; "stats final : $s1"
Stop-Tree (Get-Tree @($proc.Id) $names)
