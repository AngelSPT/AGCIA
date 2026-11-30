<#
 cap100.ps1 - capturas de la story 100 (temas Oscuro/Claro/VS Code) con PrintWindow (solo la ventana propia).
 Necesita agcia.exe con --features test-hooks y, en WSL, /tmp/qa100scene (proyecto con git + pal.sh) y /tmp/qa100iso/agm-helper (helper aislado).
   .\cap100.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps
 Estado/LOCALAPPDATA propios y socket tmux propio qa100.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-cap100", [int]$StepMs = 1500, [string[]]$Themes = @('dark', 'light', 'vscode'), [string]$Extra = '')
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/qa100scene'
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($t in $Themes) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  wsl.exe -d Ubuntu -- bash -c 'tmux -L qa100 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/qa100iso/agm-helper'
  $env:AGM_TEST_STEP_MS = "$StepMs"
  $s = "theme:$t,type:$R/pal.sh\r,treeopen:src/main.rs$Extra"
  $env:AGM_TEST_SCRIPT = $s
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 'qa100', '--session', 'qa100-0') -PassThru
  try {
    $n = ([regex]::Matches($s, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 5000)
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "100-$t.png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L qa100 kill-server 2>/dev/null; true' | Out-Null
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
