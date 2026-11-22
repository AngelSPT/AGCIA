param([int]$Rounds = 3, [string]$Root = 'C:\Users\angel\dev\qa25-ram')
$res = "$PSScriptRoot\results"
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; New-Item -ItemType Directory $env:AGM_STATE_DIR -Force | Out-Null
foreach ($r in 1..$Rounds) { foreach ($v in 'base','new') {
  $exe = "C:\Users\angel\dev\qa25-run-$(if ($v -eq 'base') {'base'} else {'new'})\agcia.exe"
  & "$PSScriptRoot\ram.ps1" -Exe $exe -ArgList '--cmd','bash','--no-tmux','--socket','qa25r' -Candidate agm -Route none -Terminals 1 -Variant "qa25-$v-r$r" -SettleSeconds 60 -OutDir $res
  Start-Sleep -Seconds 3
} }
