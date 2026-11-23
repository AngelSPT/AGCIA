param([string]$Exe,[string]$Tag,[string]$Cwd='')
$Root="$env:TEMP\agm-ram1-37"; Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state","$Root\local" -Force|Out-Null
$env:LOCALAPPDATA="$Root\local"; $env:AGM_STATE_DIR="$Root\state"
& "$PSScriptRoot\ram.ps1" -Exe $Exe -ArgList (@('--cmd','bash','--no-tmux','--socket','ram137') + $(if ($Cwd) { @('--cwd',$Cwd) } else { @() })) -Candidate agm -Route none -Terminals 1 -Variant $Tag -SettleSeconds 30 -Snapshots 3 -OutDir "$PSScriptRoot\results" | Select-Object -Last 2
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
