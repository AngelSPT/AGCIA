<#
 qa41-ram.ps1 - QA story 41: RAM (NFR-4/NFR-10) con 10 terminales REALES (tmux), base vs new, estado compartido.
 1) -Phase build: con -Exe (new) abre una carpeta y crea 9 terminales con `plus` (script test-hooks) -> state.json con 10 paneles.
 2) -Phase measure: con -Exe (base o new) reabre ESE estado (reengancha las 10 sesiones) y mide tras -Settle s en reposo
    Working Set y Private WS sumados del arbol de procesos de la app (descendientes por PPID).
 Estado -Root y socket qa41r propios.   .\qa41-ram.ps1 -Exe X -Root R -Phase build|measure -Tag base|new [-Settle 60]
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][ValidateSet('build','measure')][string]$Phase, [string]$Tag = 'x', [int]$Settle = 60, [string]$Out = '')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\common.ps1"
$Sock = 'qa41r'; $Proj = '/tmp/qa41ramproj'
New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
Set-Content "$Root\state\config.toml" "socket = `"$Sock`""
$env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/qa41/no-helper'
function Tree([int]$rootPid) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $set = @{ $rootPid = $true }; $grow = $true
  while ($grow) { $grow = $false; foreach ($q in $all) { if ($set.ContainsKey([int]$q.ParentProcessId) -and -not $set.ContainsKey([int]$q.ProcessId)) { $set[[int]$q.ProcessId] = $true; $grow = $true } } }
  $set.Keys
}
if ($Phase -eq 'build') {
  Remove-Item "$Root\state\state.json" -ErrorAction SilentlyContinue
  wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; mkdir -p $Proj /tmp/qa41; true" | Out-Null
  $env:AGM_TEST_SCRIPT = ('plus,' * 9 + 'labels'); $env:AGM_TEST_STEP_MS = '2500'
  $p = Start-Process $Exe -ArgumentList '--open', $Proj -PassThru
  Start-Sleep -Seconds 40
  Stop-Process -Id $p.Id -Force; Start-Sleep 2
  "sesiones: " + ((wsl.exe -d Ubuntu -- tmux -L $Sock list-sessions 2>&1) -join ' | ')
  return
}
Remove-Item Env:AGM_TEST_SCRIPT, Env:AGM_TEST_STEP_MS -ErrorAction SilentlyContinue
$p = Start-Process $Exe -PassThru
Start-Sleep -Seconds $Settle
$ws = 0; $pws = 0; $n = 0
foreach ($id in (Tree $p.Id)) { [uint64]$a = 0; [uint64]$b = 0; if ([W32]::Mem([uint32]$id, [ref]$a, [ref]$b)) { $ws += $a; $pws += $b; $n++ } }
$line = "{0}: procesos={1} WS={2:N1} MB PrivateWS={3:N1} MB paneles(tmux)={4}" -f $Tag, $n, ($ws / 1MB), ($pws / 1MB), ((wsl.exe -d Ubuntu -- tmux -L $Sock list-panes -a 2>&1) | Measure-Object).Count
$line
if ($Out) { Add-Content $Out $line }
Stop-Process -Id $p.Id -Force; Start-Sleep 2
