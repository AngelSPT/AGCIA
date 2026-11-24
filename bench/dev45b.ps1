<#
 dev45b.ps1 - Story 45: arranca agcia (build test-hooks) con estado/socket propios (dev45bt), el helper del worktree AISLADO
 (AGM_HELPER_BIN = /tmp/dev45b/agm-helper: XDG_RUNTIME_DIR temporal, nunca el hook.sock real) y hace capturas con PrintWindow
 (no inyecta entrada ni necesita el primer plano). Estado: C:\Users\angel\dev\dev45b\target\run.
 Uso: dev45b.ps1 -Cmd start -A '<exe>|<script de pasos>|<cwd>' [-Env 'K=V|K=V']
      dev45b.ps1 -Cmd shot -A '<png>' | info [n] | stop | cpu -A '<segundos>'
 Los pasos del script son los de AGM_TEST_SCRIPT (open:<ruta>, panel, panelkey:down, focus_session:0, activate:1...).
#>
param([Parameter(Mandatory)][string]$Cmd, [string[]]$A = @(), [string]$Env = '')
$A = @($A | ForEach-Object { $_ -split '[|]' })
$Dir = 'C:\Users\angel\dev\dev45b\target\run'; $Sock = 'dev45bt'; $PidFile = "$Dir\pid.txt"
switch ($Cmd) {
  'start' {
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
    Remove-Item $Dir -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Dir\state", "$Dir\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c "tmux -L $Sock kill-server 2>/dev/null; true" | Out-Null
    $env:LOCALAPPDATA = "$Dir\local"; $env:AGM_STATE_DIR = "$Dir\state"; $env:AGM_HELPER_BIN = '/tmp/dev45b/agm-helper'; $env:AGM_STATS = '1'
    if ($Env) { foreach ($kv in ($Env -split '[|]')) { $k, $v = $kv -split '=', 2; Set-Item -Path "Env:$k" -Value $v } }
    if ($A.Count -gt 1 -and $A[1]) { $env:AGM_TEST_SCRIPT = $A[1]; $env:AGM_TEST_STEP_MS = $(if ($env:DEV45_STEP_MS) { $env:DEV45_STEP_MS } else { '1200' }) }
    $cwd = if ($A.Count -gt 2 -and $A[2]) { $A[2] } else { '/tmp/dev45b/agcia' }
    $cmd = if ($env:DEV29_CMD) { $env:DEV29_CMD } else { 'bash' }
    $p = Start-Process -FilePath $A[0] -ArgumentList @('--cmd', $cmd, '--cwd', $cwd, '--socket', $Sock, '--session', 'dev45bt-0') -PassThru
    $p.Id | Set-Content $PidFile
    "app pid=$($p.Id) cwd=$cwd"
  }
  'shot' { $id = [int](Get-Content $PidFile); & "$PSScriptRoot\shot.ps1" -ProcessId $id -Out $A[0] }
  'info' { $n = if ($A.Count -gt 0 -and $A[0]) { [int]$A[0] } else { 30 }; Get-Content "$Dir\local\agm\logs\agm.log" -ErrorAction SilentlyContinue | Select-Object -Last $n }
  'cpu' {
    # CPU media del arbol de procesos de la app durante N segundos (suma de TotalProcessorTime de la app y sus descendientes)
    $id = [int](Get-Content $PidFile); $secs = [int]$A[0]
    function Tree($root) { $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId; $seen = New-Object 'System.Collections.Generic.HashSet[int]'; $q = New-Object System.Collections.Queue; $q.Enqueue([int]$root); while ($q.Count -gt 0) { $x = $q.Dequeue(); if ($seen.Add($x)) { foreach ($c in ($all | Where-Object { $_.ParentProcessId -eq $x -and $_.ProcessId -ne $x })) { $q.Enqueue([int]$c.ProcessId) } } }; $seen }
    function Cpu($ids) { ($ids | ForEach-Object { (Get-Process -Id $_ -ErrorAction SilentlyContinue).TotalProcessorTime.TotalSeconds } | Measure-Object -Sum).Sum }
    $ids = Tree $id; $c0 = Cpu $ids; $t0 = Get-Date; Start-Sleep -Seconds $secs; $c1 = Cpu (Tree $id); $dt = ((Get-Date) - $t0).TotalSeconds
    $nproc = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors
    "arbol de {0} procesos; CPU {1:N3} s en {2:N0} s = {3:N3} % de un nucleo ({4:N3} % del total)" -f $ids.Count, ($c1 - $c0), $dt, (100 * ($c1 - $c0) / $dt), (100 * ($c1 - $c0) / $dt / $nproc)
  }
  'stop' { try { Stop-Process -Id ([int](Get-Content $PidFile)) -Force -ErrorAction SilentlyContinue } catch {}; wsl.exe -d Ubuntu -- tmux -L $Sock kill-server 2>$null; 'parado' }
}
