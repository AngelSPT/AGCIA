<# qa32-nfr1.ps1 - QA 32: NFR-1 alternando base (12a1cab) y nuevo, n=10 por serie, 5 rondas. Estado y sockets propios (qa32n). #>
param([string]$Base='C:\Users\angel\dev\qa32-st\agcia-base.exe', [string]$New='C:\Users\angel\dev\qa32-st\agcia-new.exe',
  [string]$Startup='C:\Users\angel\dev\agm-qa32\bench\startup.ps1', [int]$Rounds=5, [int]$Reps=10)
$ErrorActionPreference='Continue'
$Dir='C:\Users\angel\dev\qa32-nfr1'; $Sock='qa32n'
function W($c){ (& wsl.exe -d Ubuntu -- bash -c $c) -join "`n" }
W "tmux -L $Sock kill-server 2>/dev/null; mkdir -p /tmp/$Sock" | Out-Null
Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$Dir\la","$Dir\out" | Out-Null
function T($n){ "{`"project`":`"$n`",`"cwd`":`"/tmp/qa32n/$n`",`"origin`":`"/tmp/qa32n/$n`",`"session`":`"qa32n$n-0`",`"cmd`":`"bash`",`"layout`":{`"root`":{`"t`":`"leaf`",`"id`":0},`"focus`":0,`"next`":1,`"panes`":[{`"id`":0,`"session`":`"qa32n$n-0`",`"kind`":`"bash`"}]}}" }
$st="{`"version`":3,`"socket`":`"$Sock`",`"tabs`":[$((T 'a')),$((T 'b')),$((T 'c'))],`"active`":0}"
[IO.File]::WriteAllText("$Dir\state.json",$st,(New-Object Text.UTF8Encoding $false))
$env:AGM_HELPER_BIN='/tmp/qa32/agm-helper'; $env:AGM_STATE_DIR=$Dir; $env:LOCALAPPDATA="$Dir\la"
foreach($round in 1..$Rounds){ foreach($v in @(@('base',$Base),@('new',$New))){
  $cpu=(Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average
  "ronda $round $($v[0]) carga=$cpu%"
  & $Startup -Exe $v[1] -Reps $Reps -Candidate "qa32r2b$($v[0])$round" -OutDir "$Dir\out" -ColdIdleSeconds 5 2>&1 | Select-String -Pattern 'p50|window' | Select-Object -Last 2
}}
W "tmux -L $Sock kill-server 2>/dev/null" | Out-Null
Get-ChildItem "$Dir\out\*.json" | ForEach-Object { $j=Get-Content $_ -Raw | ConvertFrom-Json; "{0}: p50={1} p95={2} n={3}" -f $_.Name,$j.p50,$j.p95,$j.samples.Count }
