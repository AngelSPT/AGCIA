<#
 qa36-burst.ps1 - QA 36: NFR-5 (cat de 100 MB con tmux, ventana activa) + CPU/GPU de agcia DURANTE la rafaga, base vs nuevo vs nuevo con AGM_FLWAIT=0.
 Lanza throughput.ps1 (socket qa36t, estado de prueba) y mientras corre muestrea cada 500 ms el CPU del proceso agcia (% de un nucleo)
 y la suma de 'GPU Engine' (% de utilizacion de los motores del PID). Usa fgkeep.ps1 para mantener la ventana delante.
   .\qa36-burst.ps1 -Variant new -Exe C:\...\new\agcia.exe -Reps 8 [-Flwait 0]
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Variant, [int]$Reps = 8, [string]$Flwait = '', [string]$OutDir = "")
if (-not $OutDir) { $OutDir = Join-Path $PSScriptRoot "results" }   # $PSScriptRoot puede estar vacio en el valor por defecto de param()
if ($Flwait) { $env:AGM_FLWAIT = $Flwait } else { Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue }
$fg = Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\fgkeep.ps1", '-MaxSeconds', '400' -PassThru -WindowStyle Hidden
$job = Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\throughput.ps1", '-Reps', $Reps, '-Only', 'tmux', '-Exe', $Exe, '-Variant', $Variant, '-Socket', 'qa36t', '-OutDir', $OutDir -PassThru -WindowStyle Hidden -RedirectStandardOutput "$OutDir\qa36-burst-$Variant.out"
$cpu = @(); $gpu = @(); $prev = $null; $prevT = $null; $ncores = [Environment]::ProcessorCount
while (-not $job.HasExited) {
  Start-Sleep -Milliseconds 500
  $p = Get-Process agcia -ErrorAction SilentlyContinue | Select-Object -First 1
  if (-not $p) { $prev = $null; continue }
  $t = $p.TotalProcessorTime.TotalSeconds; $now = [Diagnostics.Stopwatch]::GetTimestamp()
  if ($prev -ne $null -and $p.Id -eq $prevPid) { $cpu += 100 * ($t - $prev) / (($now - $prevT) / [Diagnostics.Stopwatch]::Frequency) }
  $prev = $t; $prevT = $now; $prevPid = $p.Id
  try { $c = (Get-Counter "\GPU Engine(pid_$($p.Id)_*)\Utilization Percentage" -ErrorAction Stop).CounterSamples; $gpu += ($c | Measure-Object CookedValue -Sum).Sum } catch {}
}
Stop-Process -Id $fg.Id -Force -ErrorAction SilentlyContinue
Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue
function M($v) { if ($v.Count) { [math]::Round(($v | Measure-Object -Average).Average, 2) } else { $null } }
$act = @($cpu | Where-Object { $_ -gt 5 })
$r = [ordered]@{ variant = $Variant; samples_cpu = $cpu.Count; cpu_mean_pct_core_active = (M $act); cpu_max_pct_core = if ($cpu.Count) { [math]::Round(($cpu | Measure-Object -Maximum).Maximum, 1) } else { $null };
                 gpu_mean_pct_active = (M @($gpu | Where-Object { $_ -gt 1 })); gpu_max_pct = if ($gpu.Count) { [math]::Round(($gpu | Measure-Object -Maximum).Maximum, 1) } else { $null } }
($r | ConvertTo-Json -Compress) | Set-Content "$OutDir\agm-none-burst-$Variant.json" -Encoding UTF8
($r | ConvertTo-Json -Compress)
Get-Content "$OutDir\qa36-burst-$Variant.out" | Select-Object -Last 4
