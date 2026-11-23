<#
 cpumon.ps1 - CPU media (% de un nucleo) de agcia durante TODA su vida (story 36, D1): para comparar rafagas `cat` entre binarios.
 Lanzar en paralelo a throughput.ps1 (que lanza una sola app). Imprime y escribe la cifra al terminar el proceso.
#>
param([int]$MaxSeconds = 600, [string]$Out = '')
$t0 = $null; $cpu = 0.0; $deadline = (Get-Date).AddSeconds($MaxSeconds)
while ((Get-Date) -lt $deadline) {
  $p = Get-Process agcia -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($p) { if (-not $t0) { $t0 = Get-Date }; try { $cpu = $p.TotalProcessorTime.TotalSeconds; $t1 = Get-Date } catch {} }
  elseif ($t0) { break }
  Start-Sleep -Milliseconds 250
}
if ($t0) { $s = "cpu_pct_core={0:N1} cpu_s={1:N1} wall_s={2:N1}" -f (100 * $cpu / ($t1 - $t0).TotalSeconds), $cpu, ($t1 - $t0).TotalSeconds; $s; if ($Out) { $s | Set-Content $Out } }
