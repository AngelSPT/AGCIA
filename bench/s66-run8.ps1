$S = 'C:\Users\angel\dev\agm-s66\bench'
$Root = "$env:TEMP\agm-s66-g"
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"
New-Item -ItemType Directory $env:AGM_STATE_DIR, $env:LOCALAPPDATA -Force | Out-Null
foreach ($r in 1..3) { foreach ($v in 'base', 'new', 'nomin') {
  $exe = "$env:TEMP\agm-s66-$v\agcia.exe"
  & "$S\startup.ps1" -Exe $exe -ArgList '--cmd', 'bash', '--no-tmux', '--socket', 's66s', '--ready-file', "$Root\ready-$v.json" -ReadyFile "$Root\ready-$v.json" -Candidate agm -Route none -Variant "s66b-$v-r$r" -Reps 10 -ColdIdleSeconds 3 -OutDir "$S\results" -Notes "s66 bisecado ventana: $v ronda $r" 2>&1 | Select-String '^->'
} }
