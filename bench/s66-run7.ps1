$S = 'C:\Users\angel\dev\agm-s66\bench'
$LOG = "$env:TEMP\agm-s66-run\local\agm\logs\agm.log"
$env:S66_CWD = '/tmp/agm-s66/small'
function In([string]$c, [string]$a = '-') { & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$S\s66-in.ps1" -Cmd $c -A $a 2>&1 | Out-String -Stream | Where-Object { $_ } }
function KillMine { Get-CimInstance Win32_Process -Filter "Name='agcia.exe'" | Where-Object { $_.ExecutablePath -like '*agm-s66*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force } }
foreach ($r in 1..5) { foreach ($v in 'base', 'new') {
  $exe = "$env:TEMP\agm-s66-$v\agcia.exe"
  In 'start' $exe | Out-Null; Start-Sleep 3
  $l = Get-Content $LOG | Where-Object { $_ -match '\] stats \{' } | Select-Object -First 1
  "$v r$r : $(($l -split '\] ')[1])"
  In 'stop' | Out-Null; KillMine; Start-Sleep 2
} }
