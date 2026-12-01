<#
 dev117-themes.ps1 - Story 117 (cierre v1.7): coste de conmutar el tema y RAM tras 20 conmutaciones con 10 terminales.
 Necesita un agcia.exe --features test-hooks (paso `themebench:<id>` de AGM_TEST_SCRIPT) y el escenario MVP (3 pestanas / 10 paneles; el
 sustituto de claude de dev117-claude-stub.sh): si no existe $Dir\state.json se crea con `dev117-cierre.ps1 -What mvp` (deja las 10 sesiones
 tmux vivas en el socket propio agm-d117-m; `dev117-cierre.ps1 -What clean` las mata).
 Linea de tiempo del guion: 45 s de asentamiento -> 20 x `themebench` (500 ms entre pasos) -> 20 s de calma. RAM (Private WS del arbol de la app,
 3 instantaneas) a los ~40 s (antes) y a los ~25 s de acabar las conmutaciones (despues). Salida: JSON en OutDir + resumen por consola.
   .\dev117-themes.ps1 -Exe ...\agm-d117-v17hooks\agcia.exe -Tag d117-r1
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Tag = 'd117', [string]$OutDir = "$PSScriptRoot\results", [string]$Dir = "$env:TEMP\agm-d117-mvp", [int]$Switches = 20)
. "$PSScriptRoot\common.ps1"
$ErrorActionPreference = 'Continue'
if (-not (Test-Path "$Dir\state.json")) { & "$PSScriptRoot\dev117-cierre.ps1" -What mvp -Exe $Exe -Tag "$Tag-prep" -Dir $Dir -Socket 'agm-d117-m' 2>&1 | Out-String -Stream | Select-Object -Last 6 }
$env:AGM_STATE_DIR = $Dir; $env:LOCALAPPDATA = "$Dir\la"
$log = "$Dir\la\agm\logs\agm.log"; Remove-Item $log -ErrorAction SilentlyContinue
$ids = 'light', 'vscode', 'dark'
$steps = @('pace=45000', 'zoomstate', 'pace=500') + (1..$Switches | ForEach-Object { "themebench:$($ids[($_ - 1) % 3])" }) + @('pace=25000', 'zoomstate')
$env:AGM_TEST_SCRIPT = ($steps -join ',')
$env:AGM_STATS = '1'
$p = Start-Process $Exe -PassThru
$names = @([IO.Path]::GetFileName($Exe))
function Snap { $t = Get-Tree @($p.Id) $names; $m = Get-Mem $t; [pscustomobject]@{ pws = $m.pws_mb; ws = $m.ws_mb; procs = $t.Count } }
try {
  Start-Sleep -Seconds 38
  $a = 1..3 | ForEach-Object { $s = Snap; Start-Sleep -Seconds 1; $s }
  "antes:   Private WS " + (($a | ForEach-Object { '{0:N1}' -f $_.pws }) -join ' / ') + " MB  procs=" + $a[-1].procs
  # espera: 45 s + 20 x 0,5 s + margen; despues 25 s de calma
  Start-Sleep -Seconds (45 - 38 + 12 + 24)
  $b = 1..3 | ForEach-Object { $s = Snap; Start-Sleep -Seconds 1; $s }
  "despues: Private WS " + (($b | ForEach-Object { '{0:N1}' -f $_.pws }) -join ' / ') + " MB  procs=" + $b[-1].procs
  $tb = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'themebench' } | ForEach-Object { if ($_ -match 'themebench (\S+) pesta.+?=(\d+) terminales=(\d+) ([\d.,]+) ms') { [pscustomobject]@{ tema = $Matches[1]; tabs = [int]$Matches[2]; terms = [int]$Matches[3]; ms = [double]($Matches[4] -replace ',', '.') } } })
  $ms = @($tb | ForEach-Object { $_.ms })
  $stats = @(Get-Content $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'stats renders' } | Select-Object -Last 2)
  if ($ms.Count -eq 0) { 'SIN conmutaciones registradas en el log: no se escribe JSON'; return }   # (Get-Pct/Write-Result con un array vacio se cuelgan)
  $pa = (Get-Pct ([double[]]($a | ForEach-Object { $_.pws })) 50); $pb = (Get-Pct ([double[]]($b | ForEach-Object { $_.pws })) 50)
  "conmutaciones registradas: $($ms.Count) | ms p50={0:N1} p95={1:N1} max={2:N1} | terminales={3}" -f (Get-Pct $ms 50), (Get-Pct $ms 95), ($ms | Measure-Object -Maximum).Maximum, ($tb | Select-Object -First 1).terms
  "delta RAM (despues - antes, mediana de 3): {0:+0.0;-0.0} MB" -f ($pb - $pa)
  $stats | ForEach-Object { "log: $_" }
  Write-Result $OutDir "agm-none-themes20-$Tag.json" 'agm' 'none' 'themes-20' 'ms' $ms ("20 conmutaciones de tema (themebench: ms hasta que acaba el cuadro con el tema nuevo) con 3 pestanas / 10 terminales; RAM = Private WS del arbol antes/despues") ([ordered]@{
    switches = $ms.Count; terminals = ($tb | Select-Object -First 1).terms; ram_before_mb = @($a | ForEach-Object { $_.pws }); ram_after_mb = @($b | ForEach-Object { $_.pws })
    ram_delta_mb = [math]::Round($pb - $pa, 2); procs_before = $a[-1].procs; procs_after = $b[-1].procs; per_switch = (($tb | ForEach-Object { "$($_.tema)=$($_.ms)" }) -join " ") })   # (log_stats fuera: ConvertTo-Json de PS 5.1 fallaba con él)
} finally {
  Remove-Item Env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue
  if (-not $p.HasExited) { $p.Refresh(); if ($p.MainWindowHandle -ne [IntPtr]::Zero) { [void][W32]::PostMessage($p.MainWindowHandle, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }; [void]$p.WaitForExit(8000); if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force } }
}
