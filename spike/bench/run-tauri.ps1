<# run-tauri.ps1 - ejecuta los benchmarks de Tauri. Uso: .\run-tauri.ps1 -What startup|latency|throughput|ram|idle|all  (resultados en results\) #>
param([ValidateSet('startup','latency','throughput','ram','idle','all')][string]$What = 'all', [ValidateSet('both','tmux','notmux')][string]$Mux = 'both')
$exe = 'C:\Users\angel\dev\gm-spike\tauri\src-tauri\target\release\spike-tauri.exe'
$res = "$PSScriptRoot\results"; $tmp = 'C:\Users\angel\dev\gm-spike\tmp\su'; New-Item -ItemType Directory -Force $tmp | Out-Null
function Kill-Tmux { & wsl.exe -d Ubuntu -- tmux -L agm-tauri kill-server 2>$null | Out-Null }
function Run-App($arglist, $timeoutMin = 30) {   # app --bench: escribe su JSON y sale sola
  $p = Start-Process $exe -ArgumentList $arglist -PassThru
  if (-not $p.WaitForExit($timeoutMin * 60000)) { $p.Kill(); Write-Warning "timeout $arglist" }
  Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $p.StartTime -and $_.MainWindowHandle -eq 0 -and $false } | Out-Null
}
if ($What -in 'startup','all') {
  Kill-Tmux
  & "$PSScriptRoot\startup.ps1" -Exe $exe -ArgList '--bench','startup','--terminals','6','--cmd','bash','--out',$tmp -ReadyFile "$tmp\tauri-a-startup-bash-tmux.json" -Candidate tauri -Route a -Variant bash-tmux -KillNames 'msedgewebview2' -OutDir $res -Notes '6 terminales bash con tmux; ready = JSON interno escrito (primer dato de terminal + arbol).'
}
if ($What -in 'latency','all') {
  foreach ($v in @(@('bash-notmux','bash','--no-tmux'), @('bash-tmux','bash',''), @('claude','claude',''))) {
    Kill-Tmux; $a = @('--bench','latency','--terminals','1','--cmd',$v[1],'--out',$res); if ($v[2]) { $a += $v[2] }
    Write-Host "latency $($v[0])"; Run-App $a 10
  }
  Kill-Tmux
}
if ($What -in 'throughput','all') {
  foreach ($k in 'cat','seq') { foreach ($t in @('--no-tmux','')) {
    if (($Mux -eq 'tmux' -and $t) -or ($Mux -eq 'notmux' -and -not $t)) { continue }
    Kill-Tmux; $a = @('--bench',"throughput-$k",'--terminals','1','--cmd','bash','--out',$res); if ($t) { $a += $t }
    Write-Host "throughput $k $t"; Run-App $a 20 } }
  Kill-Tmux
}
if ($What -in 'ram','all') {
  foreach ($n in 6,10) { Kill-Tmux
    & "$PSScriptRoot\ram.ps1" -Exe $exe -ArgList '--terminals',"$n",'--cmd','claude' -Candidate tauri -Route a -Terminals $n -Variant claude -OutDir $res -Notes "Tauri, $n terminales claude (tmux), arbol de archivos cargado."
    Kill-Tmux }
}
if ($What -in 'idle','all') {
  Kill-Tmux
  & "$PSScriptRoot\idle.ps1" -Exe $exe -ArgList '--terminals','6','--cmd','claude' -Candidate tauri -Route a -Variant claude-6 -Minutes 5 -OutDir $res -Notes 'Tauri, 6 terminales claude (tmux) inactivos.'
  Kill-Tmux
}
