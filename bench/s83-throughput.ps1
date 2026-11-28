<#
 throughput.ps1 - NFR-5 (story 83 (copia propia)): `cat` de 100 MB y `seq 1 5000000` en AGCIA (`--bench throughput`), con y sin tmux (socket propio).
 Por cada caso: n repeticiones; JSON en bench\results\agm-none-throughput-<caso>-<variante>.json con fps, p99 de frame (intervalo entre paints),
 MB/s y tiempos. Genera /tmp/agm100m.txt (100 MB de base64) en WSL si no existe. La app se cierra sola al terminar; se mata si se cuelga.
 Uso: .\throughput.ps1 [-Reps 5] [-Only notmux|tmux] [-Exe ...\agcia.exe] [-Variant sufijo] [-OutDir ...\results]
#>
param([int]$Reps = 5, [string]$Only = '', [string]$Exe = 'C:\Users\angel\dev\agm\target\release\agcia.exe', [string]$Variant = '',
      [string]$OutDir = "$PSScriptRoot\results", [string]$Socket = 'agm06t')
New-Item -ItemType Directory -Force $OutDir | Out-Null
& wsl.exe -d Ubuntu -- bash -lc 'test -s /tmp/agm100m.txt || (head -c 74000000 /dev/urandom | base64 -w 76 > /tmp/agm100m.txt); ls -l /tmp/agm100m.txt'
foreach ($mode in @('notmux', 'tmux')) {
  if ($Only -and $Only -ne $mode) { continue }
  & wsl.exe -d Ubuntu -- tmux -L $Socket kill-server 2>$null
  $v = $mode + $(if ($Variant) { "-$Variant" } else { '' })
  $a = @('--cmd', 'bash', '--cwd', '/tmp', '--socket', $Socket, '--session', "$Socket-0", '--bench', 'throughput', '--reps', $Reps, '--variant', $v, '--out', "$OutDir\agm-none-throughput.json")
  if ($mode -eq 'notmux') { $a += '--no-tmux' }
  $t = Get-Date
  $env:AGM_STATE_DIR = Join-Path $env:TEMP 'agm-d83-tpstate'  # no tocar %APPDATA%\agm real
$env:LOCALAPPDATA = Join-Path $env:TEMP 'agm-d83-tplocal'; New-Item -ItemType Directory -Force $env:LOCALAPPDATA | Out-Null  # story 36: tampoco el %LOCALAPPDATA%\agm real (logs)
  $p = Start-Process $Exe -ArgumentList $a -PassThru
  if (-not $p.WaitForExit(900000)) { "TIMEOUT ${mode}: se mata la app"; Stop-Process -Id $p.Id -Force }
  "[$mode] terminado en $([int]((Get-Date) - $t).TotalSeconds) s, salida=$($p.ExitCode)"
  & wsl.exe -d Ubuntu -- tmux -L $Socket kill-server 2>$null
  foreach ($c in 'cat', 'seq') {
    $f = "$OutDir\agm-none-throughput-$c-$v.json"
    if (Test-Path $f) { $j = Get-Content $f -Raw | ConvertFrom-Json; "[{0}] {1}: n={2} fallos={3} total p50={4:N0} ms p95={5:N0} | fps p50={6:N1} | p99 frame p50={7:N2} ms p95={8:N2} | {9:N1} MB/s" -f $mode, $c, $j.n, $j.failed, $j.p50, $j.p95, $j.fps_p50, $j.p99_frame_ms_p50, $j.p99_frame_ms_p95, $j.mb_per_s_p50 }
    else { "[$mode] ${c}: sin JSON" }
  }
}
