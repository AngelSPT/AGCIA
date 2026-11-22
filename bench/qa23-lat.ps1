<# qa23-lat.ps1 - QA 23 ronda 2: NFR-2 (--bench latency) alternando base (4d07c92) y nuevo. Estado propio, socket qa23l. #>
param([int]$Rounds = 5, [int]$First = 1, [int]$N = 200, [string]$Root = 'C:\Users\angel\dev\qa23-lat', [string]$Out = 'C:\Users\angel\dev\agm-qa23\bench\results')
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; New-Item -ItemType Directory $env:AGM_STATE_DIR -Force | Out-Null
foreach ($r in $First..($First + $Rounds - 1)) { foreach ($v in 'base','new') {
  $exe = "C:\Users\angel\dev\qa23-run-$v\agcia.exe"; $o = "$Out\agm-none-latency-qa23r2-$v-r$r.json"; Remove-Item $o -ErrorAction SilentlyContinue
  $p = Start-Process -FilePath $exe -ArgumentList '--cmd','bash','--no-tmux','--socket','qa23l','--bench','latency','--n',"$N",'--out',$o -PassThru
  $sw = [Diagnostics.Stopwatch]::StartNew(); while (-not (Test-Path $o) -and $sw.Elapsed.TotalSeconds -lt 150 -and -not $p.HasExited) { Start-Sleep -Milliseconds 500 }; Start-Sleep -Milliseconds 500
  if (Test-Path $o) { $j = Get-Content $o -Raw | ConvertFrom-Json; "{0} r{1}: n={2} app p50={3} p95={4}" -f $v,$r,$j.n,$j.app_p50,$j.app_p95 } else { "$v r${r}: SIN RESULTADO" }
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }; Start-Sleep -Seconds 2 } }
