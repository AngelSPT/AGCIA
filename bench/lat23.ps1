$Root='C:\Users\angel\dev\dev23-lat'; Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force | Out-Null
$env:LOCALAPPDATA="$Root\local"; $env:AGM_STATE_DIR="$Root\state"
$res='C:\Users\angel\dev\agm-dev23-after\res'; New-Item -ItemType Directory $res -Force | Out-Null
foreach ($r in 1..2) { foreach ($v in @(@('t14','C:\Users\angel\dev\agm-dev23-r-new\agcia.exe'),@('t13','C:\Users\angel\dev\agm-dev23-after\agcia.exe'))) {
  $out="$res\agm-none-latency-dev23-$($v[0])-r$r.json"; Remove-Item $out -ErrorAction SilentlyContinue
  $p=Start-Process $v[1] -ArgumentList '--cmd','bash','--no-tmux','--socket','dev23l','--bench','latency','--n','200','--out',$out -PassThru
  $sw=[Diagnostics.Stopwatch]::StartNew(); while(-not (Test-Path $out) -and $sw.Elapsed.TotalSeconds -lt 150 -and -not $p.HasExited){Start-Sleep -Milliseconds 500}; Start-Sleep -Milliseconds 500
  if(Test-Path $out){$j=Get-Content $out -Raw|ConvertFrom-Json; "{0} r{1}: n={2} app p50={3:N2} p95={4:N2} total p50={5:N2}" -f $v[0],$r,$j.n,$j.app_p50,$j.app_p95,$j.total_p50}else{"{0} r{1}: SIN RESULTADO" -f $v[0],$r}
  if(-not $p.HasExited){Stop-Process -Id $p.Id -Force}; Start-Sleep 2 } }
