<#
 dev122-panes.ps1 - story 122: abre N paneles (N-1 divisiones con AGM_TEST_SCRIPT) y comprueba que la app sigue viva y responde.
 Necesita agcia.exe con --features test-hooks.
   .\dev122-panes.ps1 -Exe C:\x\agcia.exe -Panes 10 -Reps 5 [-Pace 800] [-Root C:\x\run]
 Estado/LOCALAPPDATA propios, socket tmux propio s122, helper desactivado, --cmd bash, proyecto temporal. Sale 1 si alguna repeticion cae/cuelga.
#>
param([Parameter(Mandatory)][string]$Exe, [int]$Panes = 10, [int]$Reps = 5, [int]$Pace = 800, [string]$Root = "$env:TEMP\agm-dev122run", [int]$Settle = 5000, [string]$KeepLogs = '')
. "$PSScriptRoot\common.ps1"
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s122scene'
wsl.exe -d Ubuntu -- bash -c "mkdir -p $R/proj" | Out-Null
$bad = 0
# Diagnostico de cuelgue: CPU acumulada y estado de cada hilo, dos muestras separadas 3 s (hilo girando vs. bloqueado).
function Show-Threads($p) {
  $a = @{}; $p.Refresh(); foreach ($t in $p.Threads) { $a[$t.Id] = $t.TotalProcessorTime.TotalMilliseconds }
  Start-Sleep -Seconds 3; $p.Refresh()
  foreach ($t in $p.Threads) { $d = $t.TotalProcessorTime.TotalMilliseconds - $a[$t.Id]; $w = if ($t.ThreadState -eq 'Wait') { $t.WaitReason } else { '' }
    if ($d -gt 0 -or $t.ThreadState -ne 'Wait') { "   hilo $($t.Id) $($t.ThreadState) $w cpu+${d}ms" } }
  "   hilos totales: $($p.Threads.Count)"
}
for ($i = 1; $i -le $Reps; $i++) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s122 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_TEST_HELPER_MISSING = '1'
  $env:AGM_TEST_STEP_MS = "$Pace"
  $steps = @(); for ($k = 2; $k -le $Panes; $k++) { $steps += $(if ($k % 2 -eq 0) { 'split:h' } else { 'split:v' }) }
  $steps += 'sizes'
  $env:AGM_TEST_SCRIPT = ($steps -join ',')
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 's122', '--session', 's122-0') -PassThru
  try {
    Start-Sleep -Milliseconds ($Pace * ($steps.Count + 1) + $Settle)
    $p.Refresh()
    if ($p.HasExited) { $res = "CAIDA exit=0x{0:x}" -f $p.ExitCode; $bad++ }
    else {
      $h = $p.MainWindowHandle
      if ($h -ne 0 -and [W32]::Responds($h, 3000)) { $res = 'viva y responde' } else { $res = 'CUELGUE (no responde)'; $bad++; Show-Threads $p }
    }
    "rep $i : $res"
    if ($KeepLogs) { Get-ChildItem "$Root\local" -Recurse -Filter agm.log -ErrorAction SilentlyContinue | Select-Object -First 1 | ForEach-Object { Copy-Item $_.FullName (Join-Path $KeepLogs "rep$i.log") } }
    Get-ChildItem "$Root\local" -Recurse -Filter agm.log -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName | Select-String -Pattern $(if ($res -like 'viva*') { 'panic|sizes' } else { '.' }) | Select-Object -Last $(if ($res -like 'viva*') { 4 } else { 8 }) | ForEach-Object { "   $_" } }
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s122 kill-server 2>/dev/null; true' | Out-Null
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
if ($bad) { "FALLOS: $bad/$Reps"; exit 1 } else { "OK: $Reps/$Reps" }
