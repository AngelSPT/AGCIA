<#
 dev95.ps1 - Story 95 (arranque escalonado): humo FUNCIONAL con la app real (NO mide NFR-7: eso es de la 97).
 Estado aislado (AGM_STATE_DIR/LOCALAPPDATA propios, socket tmux propio) con el layout de bench\mvp-state.json
 (3 pestanas, 10 paneles `claude`, activa = la 2.a). Pasos: arranque inicial (crea las 10 sesiones), kill-server del socket de PRUEBA
 y reapertura (recuperacion con `claude --continue`, el caso mas pesado). Se reconstruye del log (`arranque escalonado: ...`):
   - la pestana activa arranca sus paneles antes que ninguno de las otras,
   - nunca hay mas de -Pool paneles de otras pestanas «arrancando» a la vez,
   - los 10 paneles acaban arrancados y con contenido, y hay 10 `claude` en marcha.
 Uso: .\dev95.ps1 -Exe C:\...\agcia.exe [-Pool 4] [-Socket agm-d95] [-Dir $env:TEMP\agm-d95] ; .\dev95.ps1 -Clean
#>
param([string]$Exe, [int]$Pool = 4, [string]$Socket = 'agm-d95', [string]$Dir = "$env:TEMP\agm-d95", [switch]$Clean)
. "$PSScriptRoot\common.ps1"
$ErrorActionPreference = 'Continue'
$fails = 0
function Fail($m) { $script:fails++; Write-Host "FAIL: $m" }
$log = "$Dir\la\agm\logs\agm.log"
function Wsl($c) { (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
if ($Clean) {
  Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket" | Out-Null
  Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue
  'limpio'; return
}
if (-not $Exe) { throw '-Exe requerido' }
function CountClaude { [int](WslS @"
n=0
for p in `$(tmux -L $Socket list-panes -a -F '#{pane_pid}'); do
  if pgrep -P "`$p" -f claude >/dev/null || [ "`$(cat /proc/`$p/comm)" = claude ]; then n=`$((n+1)); fi
done
echo `$n
"@) }
function Prep { Remove-Item "$Dir\la" -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$Dir\la", "$Dir\c" | Out-Null
  $winC = "$Dir\c"; $wslC = '/mnt/' + $winC.Substring(0, 1).ToLower() + $winC.Substring(2).Replace('\', '/')
  $st = (Get-Content "$PSScriptRoot\mvp-state.json" -Raw).Replace('@SOCK@', $Socket).Replace('@WINC_JSON@', $winC.Replace('\', '\\')).Replace('@WSLC@', $wslC)
  [IO.File]::WriteAllText("$Dir\state.json", $st.TrimStart([char]0xFEFF), (New-Object Text.UTF8Encoding $false)) }
function Run-App([int]$wait = 60) {
  $env:AGM_STATE_DIR = $Dir; $env:LOCALAPPDATA = "$Dir\la"; New-Item -ItemType Directory -Force "$Dir\la" | Out-Null
  $env:AGM_START_POOL = "$Pool"
  Remove-Item $log -ErrorAction SilentlyContinue
  $p = Start-Process $Exe -PassThru
  $dl = (Get-Date).AddSeconds($wait); $n = 0
  while ((Get-Date) -lt $dl) { Start-Sleep -Milliseconds 100
    $n = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'contenido visible' }).Count
    if ($n -ge 10) { break } }
  Start-Sleep -Seconds 2
  return [pscustomobject]@{ p = $p; visibles = $n }
}
function Close-App($p) {
  $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero) { [void][W32]::PostMessage($p.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
  [void]$p.WaitForExit(8000)
  if (-not $p.HasExited) { Write-Host "AVISO: no salio con WM_CLOSE; se mata el PID $($p.Id)"; Stop-Process -Id $p.Id -Force }
}
# Reconstruye del log el orden y la ocupacion del pool.
function Analyze([string]$tag) {
  $script:seq = 0
  $ev = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'arranque escalonado: panel (\S+)#(\d+) (arranca|listo)' } | ForEach-Object {
    if ($_ -match '^\[(\d+)\].*arranque escalonado: panel (\S+)#(\d+) (arranca|listo).*?(activa=(true|false))?') { [pscustomobject]@{ n = $script:seq++; t = [int64]$Matches[1]; key = "$($Matches[2])#$($Matches[3])"; tab = $Matches[2]; what = $Matches[4]; line = $_ } } })
  $starts = @($ev | Where-Object what -eq 'arranca'); $listos = @($ev | Where-Object what -eq 'listo')
  Write-Host ("[$tag] arranca={0} listo={1}" -f $starts.Count, $listos.Count)
  if ($starts.Count -ne 10) { Fail "[$tag] arrancaron $($starts.Count)/10 paneles" }
  $active = "$Socket-b-1"   # sesion de la pestana activa (active=1 en mvp-state.json)
  $firstOther = ($starts | Where-Object { $_.line -match 'activa=false' } | Select-Object -First 1)
  $lastActive = ($starts | Where-Object { $_.line -match 'activa=true' } | Select-Object -Last 1)
  $nAct = @($starts | Where-Object { $_.line -match 'activa=true' }).Count
  Write-Host "[$tag] paneles lanzados como activos: $nAct (esperado 3: pestana b)"
  if ($nAct -lt 3) { Fail "[$tag] la pestana activa no arranco inmediatamente sus 3 paneles" }
  $idxFirstOther = [array]::IndexOf($starts, $firstOther); $idxLastActive = [array]::IndexOf($starts, $lastActive)
  if ($firstOther -and $idxFirstOther -lt $idxLastActive) { Fail "[$tag] un panel de otra pestana arranco antes que uno de la activa" }
  # ocupacion: replay en orden temporal (los empates: primero 'listo' si el panel ya estaba)
  $inflight = @{}; $max = 0
  foreach ($e in ($ev | Sort-Object t, n)) {  # n: orden del log (Sort-Object no es estable con empates de ms)
    if ($e.what -eq 'arranca') { $inflight[$e.key] = ($e.line -match 'activa=true') } else { $inflight.Remove($e.key) }
    $others = @($inflight.GetEnumerator() | Where-Object { -not $_.Value }).Count
    if ($others -gt $max) { $max = $others }
  }
  Write-Host "[$tag] maximo de paneles de otras pestanas arrancando a la vez (por log): $max (pool=$Pool)"
  if ($max -gt $Pool) { Fail "[$tag] el pool se desbordo: $max > $Pool" }
  $v = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'contenido visible' }).Count
  Write-Host "[$tag] paneles con contenido visible: $v/10"
  if ($v -lt 10) { Fail "[$tag] solo $v/10 paneles con contenido" }
}
try {
  Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket; mkdir -p /tmp/$Socket/a /tmp/$Socket/b /tmp/$Socket/c" | Out-Null
  Prep
  $r = Run-App 90; Analyze 'inicial'
  $n = [int](Wsl "tmux -L $Socket list-panes -a | wc -l"); if ($n -ne 10) { Fail "se esperaban 10 sesiones tmux, hay $n" }
  Close-App $r.p
  # Reapertura con las sesiones vivas
  $r = Run-App 60; Analyze 'reapertura'; Close-App $r.p
  # Recuperacion: kill-server del socket de PRUEBA + reapertura (claude --continue en los 10)
  Wsl "tmux -L $Socket kill-server" | Out-Null; Start-Sleep -Seconds 1
  $r = Run-App 90; Analyze 'recuperacion'
  $rec = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'se recrea .* con `claude --continue`' }).Count
  $nc = CountClaude
  Write-Host "recuperacion: recreadas con --continue=$rec/10, paneles con claude en marcha=$nc/10"
  if ($rec -ne 10) { Fail "recuperacion: $rec/10 recreadas con --continue" }
  if ($nc -lt 10) { Fail "recuperacion: solo $nc/10 con claude" }
  Close-App $r.p
} finally {
  Wsl "tmux -L $Socket kill-server 2>/dev/null; rm -rf /tmp/$Socket" | Out-Null
}
if ($fails -gt 0) { Write-Host "RESUMEN: $fails FAIL"; exit 1 } else { Write-Host "RESUMEN: OK" }
