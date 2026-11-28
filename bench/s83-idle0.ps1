<#
 s83-idle0.ps1 - Story 83 (FR-70 AC1): reposo SIN terminales (estado vacio, pantalla de bienvenida) base/nuevo alternados; 3 min cada uno.
 Estado/LOCALAPPDATA propios (%TEMP%\agm-d83-idle0); sin entrada ni tmux. Se mide con idle.ps1 (CPU del arbol) y AGM_STATS (renders/wakeups).
#>
param([int]$Minutes = 3, [int]$Rounds = 1)
$B = "$env:TEMP\agm-d83-base\agcia.exe"; $N = "$env:TEMP\agm-d83-new\agcia.exe"; $Root = "$env:TEMP\agm-d83-idle0"
foreach ($r in 1..$Rounds) { foreach ($v in 'base', 'new') {
  $exe = if ($v -eq 'base') { $B } else { $N }
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
  Set-Content "$Root\state\state.json" '{"version":3,"socket":"agm-d83-i0","tabs":[],"active":0,"tree_hidden":true}' -Encoding ASCII
  "=== idle0 $v ronda $r $(Get-Date -Format HH:mm:ss)"
  & "$PSScriptRoot\idle.ps1" -Exe $exe -Candidate agm -Route none -Variant "s83-$v-r$r-sinterm" -Minutes $Minutes -SettleSeconds 20 -OutDir "$PSScriptRoot\results" -Notes 'story 83: sin terminales (estado vacio)' 2>&1 | Out-String -Stream | Select-Object -Last 3
  Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-String 'stats renders' | Select-Object -First 1 | ForEach-Object { "primera: $($_.Line)" }
  Get-Content "$Root\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-String 'stats renders' | Select-Object -Last 1 | ForEach-Object { "ultima: $($_.Line)" }
} }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
