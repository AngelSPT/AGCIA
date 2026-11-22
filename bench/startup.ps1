<#
 startup.ps1 - arranque de un candidato (gpui, tauri, Windows Terminal...), 1 arranque "frío" + N "templados".
 Tiempo (Stopwatch/QPC) desde justo antes de Process.Start (CreateProcess) hasta:
   - window_ms : ventana visible de nivel superior que RESPONDE (SendMessageTimeout), y
   - ready_ms  : (opcional) la app escribe su JSON de startup (-ReadyFile) o aparece -ReadyMarker.
 Ventana: por MainWindowHandle del proceso lanzado; o, si es un lanzador (wt.exe), por ventana nueva de clase -WindowClass.
 Ejemplos:
   .\startup.ps1 -Exe C:\...\spike-tauri.exe -ArgList '--bench','startup','--out','C:\tmp' -ReadyFile C:\tmp\tauri-a-startup-bash-notmux.json -Candidate tauri -Route a -Variant bash-notmux
   .\startup.ps1 -Exe wt.exe -ArgList '-w','spike','new-tab','wsl.exe' -WindowClass CASCADIA_HOSTING_WINDOW_CLASS -Candidate wt -Route a
#>
param(
  [Parameter(Mandatory)][string]$Exe, [string[]]$ArgList = @(), [int]$Reps = 10,
  [string]$Candidate = 'cand', [string]$Route = 'a', [string]$Variant = '',
  [string]$ReadyFile = '', [string]$ReadyMarker = '', [string]$WindowClass = '',
  [string]$KillNames = '',          # nombres de proceso a matar tras cada arranque (además del árbol), p.ej. 'msedgewebview2,WindowsTerminal'
  [string]$CloseNewWindows = '',    # clase de ventana a cerrar al terminar (wt)
  [switch]$KillTmux,                # mata el servidor tmux (-L agm) y agm-helper antes de cada arranque: sesiones nuevas, no reanudadas
  [int]$ColdIdleSeconds = 30, [int]$TimeoutSec = 30, [string]$OutDir = "$PSScriptRoot\results", [string]$Notes = '')
. "$PSScriptRoot\common.ps1"
Use-TestState   # story 36: LOCALAPPDATA/AGM_STATE_DIR de prueba (nunca el estado real)

function Get-WinSet { $s = @{}; foreach ($w in [W32]::Windows()) { $f = $w.Split('|'); if (-not $WindowClass -or $f[2] -eq $WindowClass) { $s[$f[0]] = $f } }; return $s }
function Remove-Cand($proc, $before) {
  # cierra todo lo que arrancó: árbol del proceso + nombres indicados creados después del lanzamiento
  try { $t = Get-Tree @($proc.Id) @(); Stop-Tree $t } catch {}
  if ($script:newPids) { foreach ($id in $script:newPids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } }
  foreach ($n in ($KillNames -split ',' | Where-Object { $_ })) { Get-Process -Name $n -ErrorAction SilentlyContinue | Where-Object { -not $before.ContainsKey($_.Id) } | Stop-Process -Force -ErrorAction SilentlyContinue }
}

function Run-One {
  if ($KillTmux) { & wsl.exe -d Ubuntu -- tmux -L agm kill-server 2>$null | Out-Null; & wsl.exe -d Ubuntu -- pkill -x agm-helper 2>$null | Out-Null; Start-Sleep -Milliseconds 500 }
  if ($ReadyFile) { Remove-Item $ReadyFile -ErrorAction SilentlyContinue }
  if ($ReadyMarker) { Remove-Item $ReadyMarker -ErrorAction SilentlyContinue }
  $beforeProcs = @{}; Get-Process | ForEach-Object { $beforeProcs[$_.Id] = 1 }
  $beforeWin = if ($WindowClass) { Get-WinSet } else { @{} }
  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $p = Start-Candidate $Exe $ArgList
  $tWin = $null; $tReady = $null; $internal = $null
  while ($sw.Elapsed.TotalSeconds -lt $TimeoutSec) {
    if ($null -eq $tWin) {
      if ($WindowClass) {
        foreach ($kv in (Get-WinSet).GetEnumerator()) { if (-not $beforeWin.ContainsKey($kv.Key) -and [W32]::Responds([IntPtr][int64]$kv.Key, 200)) { $tWin = $sw.Elapsed.TotalMilliseconds; $script:winPid = [int]$kv.Value[1]; break } }
      } else {
        $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero -and [W32]::Responds($p.MainWindowHandle, 200)) { $tWin = $sw.Elapsed.TotalMilliseconds }
      }
    }
    if ($null -eq $tReady -and (($ReadyFile -and (Test-Path $ReadyFile) -and (Get-Item $ReadyFile).Length -gt 0) -or ($ReadyMarker -and (Test-Path $ReadyMarker)))) { $tReady = $sw.Elapsed.TotalMilliseconds }
    $needReady = $ReadyFile -or $ReadyMarker
    if ($null -ne $tWin -and ((-not $needReady) -or $null -ne $tReady)) { break }
    Start-Sleep -Milliseconds 2
  }
  if ($ReadyFile -and (Test-Path $ReadyFile)) { Start-Sleep -Milliseconds 100; try { $j = Get-Content $ReadyFile -Raw | ConvertFrom-Json; $internal = $j } catch {} }
  $script:newPids = @(Get-Process | Where-Object { -not $beforeProcs.ContainsKey($_.Id) -and ($KillNames -split ',') -contains $_.ProcessName } | ForEach-Object Id)
  if ($WindowClass -and $CloseNewWindows) { foreach ($kv in (Get-WinSet).GetEnumerator()) { if (-not $beforeWin.ContainsKey($kv.Key)) { [W32]::PostMessage([IntPtr][int64]$kv.Key, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null } }; Start-Sleep -Milliseconds 500 }
  Remove-Cand $p $beforeProcs
  Start-Sleep -Milliseconds 1500
  return [pscustomobject]@{ window = $tWin; ready = $tReady; internal = $internal }
}

# --- frío: sin proceso del candidato en marcha y tras ColdIdleSeconds de reposo (no se puede vaciar la caché de ficheros sin admin/reinicio)
Write-Host "Frío: reposo $ColdIdleSeconds s sin el candidato..."; Start-Sleep -Seconds $ColdIdleSeconds
$cold = Run-One
Write-Host ("frio  window={0:N0} ms ready={1:N0} ms" -f $cold.window, $cold.ready)
$ik = @{}
$win = @(); $rdy = @(); $int = @(); $first = @(); $tree = @(); $walk = @(); $js = @()
for ($i = 1; $i -le $Reps; $i++) {
  $r = Run-One
  Write-Host ("templado {0}: window={1:N0} ms ready={2:N0} ms" -f $i, $r.window, $r.ready)
  if ($null -ne $r.window) { $win += $r.window }; if ($null -ne $r.ready) { $rdy += $r.ready }
  if ($r.internal) { foreach ($pr in $r.internal.PSObject.Properties) { if ($pr.Name -like '*_ms' -and $pr.Value -is [array] -and $pr.Value.Count -eq 1 -and $pr.Value[0] -is [ValueType]) { if (-not $ik.ContainsKey($pr.Name)) { $ik[$pr.Name] = @() }; $ik[$pr.Name] += [double]$pr.Value[0] } }; $int += $r.internal.samples[0]; if ($r.internal.first_term_data_ms) { $first += $r.internal.first_term_data_ms }; if ($r.internal.tree_ms) { $tree += $r.internal.tree_ms }; if ($r.internal.tree_walk_ms) { $walk += $r.internal.tree_walk_ms }; if ($r.internal.js_main_start_ms) { $js += $r.internal.js_main_start_ms } }
}
$name = "$Candidate-$Route-startup" + $(if ($Variant) { "-$Variant" } else { '' }) + '.json'
$extra = [ordered]@{
  variant = $Variant; cold = [ordered]@{ window_ms = $cold.window; ready_ms = $cold.ready; internal_ms = $(if ($cold.internal) { $cold.internal.samples[0] }) }
  warm_ready_ms = $rdy; warm_ready_p50 = (Get-Pct $rdy 50); warm_ready_p95 = (Get-Pct $rdy 95)
  internal_first_frame_ms = $int; internal_first_frame_p50 = (Get-Pct $int 50); internal_first_frame_p95 = (Get-Pct $int 95)
  internal_first_term_data_ms = $first; internal_first_term_data_p50 = (Get-Pct $first 50); internal_tree_ready_p50 = (Get-Pct $tree 50); internal_tree_walk_p50 = (Get-Pct $walk 50); internal_js_main_start_p50 = (Get-Pct $js 50)
}
$n = "samples = $Reps arranques templados, tiempo externo CreateProcess -> ventana visible que responde (Stopwatch). Frio = 1 arranque aparte tras $ColdIdleSeconds s sin el candidato, sin vaciar la cache de ficheros (sin admin ni reinicio). $Notes"
foreach ($k in ($ik.Keys | Sort-Object)) { $extra["int_$k"] = $ik[$k]; $extra["int_${k}_p50"] = (Get-Pct $ik[$k] 50); $extra["int_${k}_p95"] = (Get-Pct $ik[$k] 95) }
if ($cold.internal) { $ci = [ordered]@{}; foreach ($pr in $cold.internal.PSObject.Properties) { if ($pr.Name -like '*_ms' -and $pr.Value -is [array] -and $pr.Value.Count -eq 1) { $ci[$pr.Name] = $pr.Value[0] } }; $extra['cold_internal'] = $ci }
Write-Result $OutDir $name $Candidate $Route 'startup' 'ms' $win $n $extra
# Fallos como FAIL (no silenciosos): arranques sin ventana que responda dentro de -TimeoutSec.
$bad = $Reps - $win.Count + $(if ($null -eq $cold.window) { 1 } else { 0 })
if ($bad -gt 0) { Write-Host "FAIL: $bad arranque(s) sin ventana que responda en $TimeoutSec s"; exit 1 }
