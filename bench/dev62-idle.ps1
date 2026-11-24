param([int]$Sec = 10)
$seen = @{}; $end = (Get-Date).AddSeconds($Sec)
while ((Get-Date) -lt $end) { Get-Process -Name 'git' -ErrorAction SilentlyContinue | ForEach-Object { $seen[$_.Id] = 1 }; Start-Sleep -Milliseconds 20 }
"procesos git vistos en $Sec s de reposo: $($seen.Count)"
$p = Get-Process -Id ([int](Get-Content 'C:\Users\angel\dev\agm-s62-run\pid.txt'))
$c0 = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep -Seconds 5; $p.Refresh()
"CPU de agcia en 5 s de reposo: $([math]::Round($p.TotalProcessorTime.TotalMilliseconds - $c0)) ms"
