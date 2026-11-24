param([string]$Mode)
$Root='C:\Users\angel\dev\qa44idle'
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$Root\state","$Root\local","$Root\P" -Force | Out-Null
Set-Content "$Root\state\config.toml" "cmd = `"bash`"`nsocket = `"qa44i`"" -Encoding ASCII
$env:LOCALAPPDATA="$Root\local"; $env:AGM_STATE_DIR="$Root\state"; $env:AGM_STATS='1'
if($Mode -eq 'open'){ $env:AGM_TEST_SCRIPT='menu' } else { Remove-Item env:AGM_TEST_SCRIPT -ErrorAction SilentlyContinue }
$p = Start-Process 'C:\Users\angel\dev\qa44bin\hooks\agcia.exe' -ArgumentList '--open',"$Root\P" -PassThru
try {
 Start-Sleep 25
 $t0=$p.TotalProcessorTime.TotalSeconds; $sw=[Diagnostics.Stopwatch]::StartNew()
 Start-Sleep 90
 $p.Refresh(); $t1=$p.TotalProcessorTime.TotalSeconds
 "{0}: CPU agcia {1:N3} s en {2:N0} s = {3:N3} % de un nucleo" -f $Mode,($t1-$t0),$sw.Elapsed.TotalSeconds,(100*($t1-$t0)/$sw.Elapsed.TotalSeconds)
 $log="$Root\local\agm\logs\agm.log"
 $fs=New-Object IO.FileStream($log,'Open','Read','ReadWrite,Delete'); $sr=New-Object IO.StreamReader($fs); $txt=$sr.ReadToEnd(); $sr.Close()
 ($txt -split "`n" | Where-Object { $_ -match 'stats renders|menu archivo' } | Select-Object -Last 14) -join "`n"
} finally { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; wsl.exe -d Ubuntu -- tmux -L qa44i kill-server 2>$null }
