$B='C:\Users\angel\dev\agm-qa25\bench'; $L='C:\Users\angel\dev\qa25-bench-all.log'
function Log($m){ ("{0} load={1} {2}" -f (Get-Date -f HH:mm:ss),(Get-CimInstance Win32_Processor|Measure LoadPercentage -Average).Average,$m) | Add-Content $L }
Remove-Item $L -ea 0
foreach($t in 'a','b'){ foreach($v in 'base','new'){ Log "bench25 $v-$t"; & "$B\qa25-bench.ps1" -Exe "C:\Users\angel\dev\qa25-run-$v\agcia.exe" -Tag "qa25-$v-$t" -Rounds 3 *>&1 | Add-Content $L } }
Log 'nfr1'; & "$B\nfr1-25.ps1" -Rounds 5 -Reps 10 *>&1 | Add-Content $L
Log 'ram'; & "$B\qa25-ram.ps1" -Rounds 3 *>&1 | Add-Content $L
Log 'DONE-1'
