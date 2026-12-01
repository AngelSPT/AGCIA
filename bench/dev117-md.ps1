<#
 dev117-md.ps1 - Story 117 (cierre v1.7): coste de Markdown con el ejemplo md_demo (sin proyecto, helper ni sesiones; ejemplo de agm-ui con test-hooks).
   - abrir: PRIMER_FRAME_MS (parseo + aplanado + primer cuadro) con el manual real (docs/manual-usuario.md, ~83 KB) y con 100 KB, n=10
   - cuadros: `--frame-bench 300`: 300 cuadros seguidos saltando de encabezado en encabezado (peor caso de scroll: cada cuadro forma otra zona)
              en los 3 temas; p50/p95/p99/max del intervalo entre cuadros y cuantos > 16,7 ms
   - reposo: `--stats-secs 6` -> `renders` constante (0 repintados) y CPU en reposo
 Salida: results\agm-none-md-<Tag>.json (resumen) y lineas por consola.
   .\dev117-md.ps1 -Md C:\x\docs\manual-usuario.md -Exe C:\x\md_demo.exe
#>
param([Parameter(Mandatory)][string]$Md, [Parameter(Mandatory)][string]$Exe, [string]$OutDir = "$PSScriptRoot\results", [string]$Tag = 'd117', [int]$Reps = 10, [int]$Frames = 300)
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
New-Item -ItemType Directory -Force $OutDir | Out-Null
$Md = (Resolve-Path $Md).Path
function Run([string[]]$a, [int]$waitMs, [switch]$untilExit, [int]$maxS = 120) {
  $log = Join-Path $env:TEMP ("agm-d117-md-" + [guid]::NewGuid().ToString('N') + '.log')
  $p = Start-Process -FilePath $Exe -ArgumentList $a -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
  try {
    if ($untilExit) { [void]$p.WaitForExit($maxS * 1000) } else { Start-Sleep -Milliseconds $waitMs }
    $cpu = $null; if (-not $p.HasExited) { $c0 = $p.TotalProcessorTime.TotalMilliseconds; $cpu = $c0 }
    return [pscustomobject]@{ out = (Get-Content $log -ErrorAction SilentlyContinue) -join "`n"; p = $p; log = $log }
  } catch { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; throw }
}
function Done($r) { Stop-Process -Id $r.p.Id -Force -ErrorAction SilentlyContinue; Wait-Process -Id $r.p.Id -Timeout 10 -ErrorAction SilentlyContinue; Remove-Item $r.log, "$($r.log).err" -Force -ErrorAction SilentlyContinue }
function Pct([double[]]$v, [double]$q) { $s = $v | Sort-Object; if (-not $s) { return $null }; $i = ($s.Count - 1) * $q / 100; $lo = [math]::Floor($i); $hi = [math]::Ceiling($i); [math]::Round($s[$lo] + ($s[$hi] - $s[$lo]) * ($i - $lo), 2) }
$res = [ordered]@{}
# abrir
foreach ($case in @(@{ n = 'manual-83KB'; extra = @() }, @{ n = 'md-100KB'; extra = @('--bytes', '102400') })) {
  $v = @(); $nw = @()
  foreach ($i in 1..$Reps) {
    $r = Run (@('--file', $Md) + $case.extra) 2500
    if ($r.out -match 'PRIMER_FRAME_MS=([\d.]+)') { $v += [double]$Matches[1] }
    if ($r.out -match 'NEW_MS=([\d.]+)') { $nw += [double]$Matches[1] }
    Done $r
  }
  $res["abrir-$($case.n)"] = [ordered]@{ primer_frame_ms = $v; p50 = (Pct $v 50); p95 = (Pct $v 95); max = ($v | Measure-Object -Maximum).Maximum; new_ms_p50 = (Pct $nw 50) }
  "abrir $($case.n): primer cuadro p50={0} p95={1} max={2} ms (n={3}); NEW_MS p50={4}" -f $res["abrir-$($case.n)"].p50, $res["abrir-$($case.n)"].p95, $res["abrir-$($case.n)"].max, $v.Count, $res["abrir-$($case.n)"].new_ms_p50
}
# cuadros (3 temas)
foreach ($th in 'dark', 'light', 'vscode') {
  foreach ($case in @(@{ n = 'manual-83KB'; extra = @() }, @{ n = 'md-100KB'; extra = @('--bytes', '102400') })) {
    $r = Run (@('--file', $Md, '--theme', $th, '--frame-bench', "$Frames") + $case.extra) 0 -untilExit
    $m = [regex]::Match($r.out, 'FRAME_BENCH_RESULT n=(\d+) p50=([\d.]+) p95=([\d.]+) p99=([\d.]+) max=([\d.]+) mayores_16_7ms=(\d+)')
    Done $r
    if ($m.Success) { $res["cuadros-$($case.n)-$th"] = [ordered]@{ n = [int]$m.Groups[1].Value; p50 = [double]$m.Groups[2].Value; p95 = [double]$m.Groups[3].Value; p99 = [double]$m.Groups[4].Value; max = [double]$m.Groups[5].Value; mayores_16_7ms = [int]$m.Groups[6].Value } }
    else { $res["cuadros-$($case.n)-$th"] = 'SIN RESULTADO' }
    "cuadros $($case.n) $th : " + $(if ($m.Success) { $m.Value } else { 'SIN RESULTADO' })
  }
}
# reposo
foreach ($th in 'dark', 'light', 'vscode') {
  $r = Run @('--file', $Md, '--bytes', '102400', '--theme', $th, '--stats-secs', '6') 4000
  $c0 = $r.p.TotalProcessorTime.TotalMilliseconds; Start-Sleep -Seconds 8; $c1 = $r.p.TotalProcessorTime.TotalMilliseconds
  $o = (Get-Content $r.log) -join "`n"; $rend = @([regex]::Matches($o, 'renders=(\d+)') | ForEach-Object { [int]$_.Groups[1].Value })
  Done $r
  $res["reposo-100KB-$th"] = [ordered]@{ renders = $rend; cpu_ms_en_8s = [math]::Round($c1 - $c0, 1) }
  "reposo 100KB $th : renders=" + ($rend -join ',') + " | CPU {0:N1} ms en 8 s" -f ($c1 - $c0)
}
$res | ConvertTo-Json -Depth 5 | Set-Content "$OutDir\agm-none-md-$Tag.json" -Encoding UTF8
