<#
 dev97-ramhist.ps1 - Story 97 (cierre v1.6, FR-73 AC4): RAM por panel con tmux al llenar el historial. 1 pestana con 6 terminales bash sobre tmux
 (socket propio agm-d97-h); se mide el Private WS del arbol de la app en reposo (A) y despues de que cada panel imprima `seq 1 40000` (B,
 mas que el historial interno de alacritty de v1.5: 10 000 lineas). delta = B - A: en v1.5 crece (alacritty guarda 10 000 lineas por panel);
 en v1.6 (`scrolling_history = 0` con tmux) no deberia. Sin entrada inyectada en Windows (send-keys a MIS sesiones del socket agm-d97-h).
   .\dev97-ramhist.ps1 -Exe ...\agcia.exe -Tag base-r1
#>
param([Parameter(Mandatory)][string]$Exe, [string]$Tag = 'x', [int]$Lines = 40000)
. "$PSScriptRoot\common.ps1"
$ErrorActionPreference = 'Continue'
$Root = "$env:TEMP\agm-d97-ramhist"; $res = "$PSScriptRoot\results"; $S = 'agm-d97-h'
function WslS([string]$script) { (($script -replace "`r", '') + "`n#" | & wsl.exe -d Ubuntu -- bash -s) -join "`n" }
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_STATS = '1'
WslS "tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; mkdir -p /tmp/$S/p1" | Out-Null
$leaf = { param($i) "{`"t`":`"leaf`",`"id`":$i}" }
$col = { param($a, $b, $c) "{`"t`":`"split`",`"axis`":`"v`",`"ratio`":333333,`"a`":$(& $leaf $a),`"b`":{`"t`":`"split`",`"axis`":`"v`",`"ratio`":500000,`"a`":$(& $leaf $b),`"b`":$(& $leaf $c)}}" }
$panes = (0..5 | ForEach-Object { "{`"id`":$_,`"session`":`"h1-$_`",`"kind`":`"bash`"}" }) -join ','
$layout = "{`"root`":{`"t`":`"split`",`"axis`":`"h`",`"ratio`":500000,`"a`":$(& $col 0 1 2),`"b`":$(& $col 3 4 5)},`"focus`":0,`"next`":6,`"panes`":[$panes]}"
[IO.File]::WriteAllText("$Root\state\state.json", "{`"version`":3,`"socket`":`"$S`",`"tabs`":[{`"project`":`"p1`",`"cwd`":`"/tmp/$S/p1`",`"origin`":`"/tmp/$S/p1`",`"session`":`"h1-0`",`"cmd`":`"bash`",`"layout`":$layout}],`"active`":0,`"tree_hidden`":true}", (New-Object Text.UTF8Encoding $false))
$load = (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
$p = Start-Candidate $Exe @()
Start-Sleep -Seconds 30
function Snap { $v = @(); foreach ($i in 1..5) { $m = Get-Mem (Get-Tree @($p.Id) @('agcia.exe')); $v += $m.pws_mb; Start-Sleep -Seconds 2 }; (Get-Pct $v 50) }
$a = Snap
WslS "for s in 0 1 2 3 4 5; do tmux -L $S send-keys -t `"=h1-`$s:`" 'clear; seq 1 $Lines; echo FIN' Enter; done" | Out-Null
Start-Sleep -Seconds 40
$b = Snap
$np = (WslS "tmux -L $S list-panes -a | wc -l").Trim()
$o = [ordered]@{ tag = $Tag; exe = $Exe; panes = $np; lines = $Lines; host_load_pct = $load; reposo_pws_mb = $a; tras_historial_pws_mb = $b; delta_mb = [math]::Round($b - $a, 1); delta_por_panel_mb = [math]::Round(($b - $a) / 6, 1) }
"$Tag : A=$a MB, B=$b MB, delta=$($o.delta_mb) MB ($($o.delta_por_panel_mb) MB/panel), paneles tmux=$np, carga host=$load %"
[IO.File]::WriteAllText("$res\dev97-ramhist-$Tag.json", ($o | ConvertTo-Json), (New-Object Text.UTF8Encoding $false))
Stop-Tree (Get-Tree @($p.Id) @('agcia.exe'))
WslS "tmux -L $S kill-server 2>/dev/null; rm -rf /tmp/$S; true" | Out-Null
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
