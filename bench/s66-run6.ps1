param([string]$Exe = "$env:TEMP\agm-s66-hooks\agcia.exe", [string]$Tag = 'new')
$S = 'C:\Users\angel\dev\agm-s66\bench'
$LOG = "$env:TEMP\agm-s66-run\local\agm\logs\agm.log"
$env:S66_CWD = '/tmp/agm-s66/repo21k'; $env:S66_HELPER = '/tmp/agm-s66/agm-helper'
function In([string]$c, [string]$a = '-') { & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$S\s66-in.ps1" -Cmd $c -A $a 2>&1 | Out-String -Stream | Where-Object { $_ } }
function KillMine { Get-CimInstance Win32_Process -Filter "Name='agcia.exe'" | Where-Object { $_.ExecutablePath -like '*agm-s66*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force } }
function LastGit { (Get-Content $LOG -ErrorAction SilentlyContinue | Where-Object { $_ -match '\] git: ' } | Select-Object -Last 1) }
function Wsl([string]$c) { (wsl.exe -d Ubuntu --exec bash -c $c) }
Wsl 'cd /tmp/agm-s66/repo21k && git checkout -q -- . && git clean -fdq && echo limpio' | Out-Null
In 'start' $Exe | Out-Null; Start-Sleep 10
"inicial:"; Get-Content $LOG | Where-Object { $_ -match 'git: |arbol:' } | Select-Object -First 4
$p = Get-Process -Id ([int](Get-Content "$env:TEMP\agm-s66-run\pid.txt"))
$c0 = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 10; $p.Refresh(); "CPU agcia en 10 s de reposo con el repo de 20 k abierto: $([math]::Round($p.TotalProcessorTime.TotalMilliseconds - $c0)) ms"
$acts = @('echo z >> d1/f1.rs', 'echo n > nuevo.txt', 'git add nuevo.txt', 'git reset -q nuevo.txt; rm nuevo.txt', 'echo q >> d50/sub/g9.txt', 'git checkout -q -- .')
foreach ($a in $acts) {
  $before = LastGit
  $t0 = [long](Wsl "cd /tmp/agm-s66/repo21k && date +%s%3N && ($a)" | Select-Object -First 1)
  $dl = (Get-Date).AddSeconds(8); do { Start-Sleep -Milliseconds 25; $now = LastGit } while ($now -eq $before -and (Get-Date) -lt $dl)
  if ($now -eq $before) { "$a : SIN refresco en 8 s" } else { $ts = [long](($now -split '[\[\]]')[1]); "$a : refresco a $($ts - $t0) ms -> $(($now -split '\] ')[1])" }
  Start-Sleep 2
}
$p.Refresh(); $m = Get-Process -Id $p.Id; "RAM privada final: $([math]::Round($m.PrivateMemorySize64 / 1MB, 1)) MB"
In 'shot' "$env:TEMP\agm-s66-git21k.png" | Out-Null
In 'stop' | Out-Null; KillMine
