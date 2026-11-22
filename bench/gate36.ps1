<#
 gate36.ps1 - mediciones de la story 36 (vsync de GPUI con FRAME_LATENCY_WAITABLE_OBJECT, NFR-1/2/5/6).
 Necesita DOS binarios con conpty.dll/OpenConsole.exe/tmux\agm.conf al lado: -Base (master) y -New (con el parche).
 Siempre con LOCALAPPDATA/AGM_STATE_DIR de prueba (-Root) y sockets dev36*: no toca estado ni sockets reales.
   .\gate36.ps1 -What latency -Base ...\base\agcia.exe -New ...\new\agcia.exe -Rounds 5     # NFR-2 --bench latency n=200, base/new alternados (+ new con AGM_FLWAIT=0 con -Control)
   .\gate36.ps1 -What idle    -Base ... -New ... -Rounds 3 -Minutes 5                       # NFR-6, n=3, alternado
   .\gate36.ps1 -What startup -Base ... -New ... -Rounds 5 -Reps 10                         # NFR-1 templado
   .\gate36.ps1 -What cat     -Exe ...\agcia.exe -Reps 20                                  # NFR-5: cat de 100 MB, max_frame_ms
 Anota la carga del host antes y despues de cada bloque.
#>
param([Parameter(Mandatory)][ValidateSet('latency','idle','startup','cat')][string]$What, [string]$Base, [string]$New, [string]$Exe,
  [string]$Root = 'C:\Users\angel\dev\dev36-run', [int]$Rounds = 5, [int]$Reps = 10, [int]$N = 200, [int]$First = 1, [int]$Minutes = 5,
  [string]$Tag = 'dev36', [string]$Only = '', [switch]$Control, [switch]$NoBase)
. "$PSScriptRoot\focus.ps1"
$res = "$PSScriptRoot\results"
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
New-Item -ItemType Directory $env:AGM_STATE_DIR, $env:LOCALAPPDATA -Force | Out-Null
function Load { (1..3 | ForEach-Object { (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime; Start-Sleep 1 } | Measure-Object -Average).Average }
"carga CPU host antes: {0:N1} %" -f (Load)
switch ($What) {
  'latency' {
    $variants = @(@{ name='base'; exe=$Base; fl='' }, @{ name='new'; exe=$New; fl='' })
    if ($Control) { $variants += @{ name='newoff'; exe=$New; fl='0' } }
    if ($NoBase) { $variants = @($variants | Where-Object { $_.name -ne 'base' }) }
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in $variants) {
      $out = "$res\agm-none-latency-$Tag-$($v.name)-r$r.json"; Remove-Item $out -ErrorAction SilentlyContinue
      if ($v.fl) { $env:AGM_FLWAIT = $v.fl } else { Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue }
      $p = Start-Process -FilePath $v.exe -ArgumentList '--cmd','bash','--no-tmux','--socket','dev36l','--bench','latency','--n',"$N",'--out',$out -PassThru
      Start-Sleep -Seconds 4
      $fgp = 0; try { $fg = [FG]::GetForegroundWindow(); $fgp = (Get-Process | Where-Object { $_.MainWindowHandle -eq $fg } | Select-Object -First 1).Id } catch {}
      $fgState = if ($fgp -eq $p.Id) { 'FG-propio' } else { 'otra-ventana-delante' }
      $sw = [Diagnostics.Stopwatch]::StartNew()
      while (-not (Test-Path $out) -and $sw.Elapsed.TotalSeconds -lt 150 -and -not $p.HasExited) { Start-Sleep -Milliseconds 500 }
      Start-Sleep -Milliseconds 500
      if (Test-Path $out) { $j = Get-Content $out -Raw | ConvertFrom-Json; "{0} r{1}: n={2} app p50={3} p95={4} {6} carga={5:N0}%" -f $v.name,$r,$j.n,$j.app_p50,$j.app_p95,(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime,$fgState } else { "{0} r{1}: SIN RESULTADO" -f $v.name,$r }
      if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
      Remove-Item env:AGM_FLWAIT -ErrorAction SilentlyContinue
      Start-Sleep -Seconds 2
    } }
  }
  'idle' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base','new') {
      $exe = if ($v -eq 'base') { $Base } else { $New }
      & "$PSScriptRoot\idle.ps1" -Exe $exe -ArgList '--cmd','bash','--no-tmux','--socket','dev36i' -Candidate agm -Route none -Variant "$Tag-$v-r$r" -Minutes $Minutes -SettleSeconds 30 -OutDir $res -Notes "story 36 NFR-6: $v alternado, ronda $r (1 terminal bash sin tmux)"
      Start-Sleep -Seconds 3
    } }
  }
  'startup' {
    foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base','new') {
      $exe = if ($v -eq 'base') { $Base } else { $New }
      & "$PSScriptRoot\startup.ps1" -Exe $exe -ArgList '--cmd','bash','--no-tmux','--socket','dev36s','--ready-file',"$Root\ready-$v.json" -ReadyFile "$Root\ready-$v.json" -Candidate agm -Route none -Variant "$Tag-$v-r$r" -Reps $Reps -ColdIdleSeconds 3 -OutDir $res -Notes "story 36 NFR-1: $v alternado, ronda $r"
    } }
  }
  'cat' {
    & "$PSScriptRoot\throughput.ps1" -Reps $Reps -Only $(if ($Only) { $Only } else { 'tmux' }) -Exe $Exe -Variant $Tag -OutDir $res -Socket dev36t
  }
}
"carga CPU host despues: {0:N1} %" -f (Load)
