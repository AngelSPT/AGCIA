<#
 cap121.ps1 - capturas de la story 121 (barra de estado por tema) con PrintWindow (solo la ventana propia).
 Necesita agcia.exe con --features test-hooks y, en WSL, /tmp/s121scene (proyecto con git + pal.sh) y /tmp/s121iso/agm-helper (helper aislado).
   .\cap121.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps
 Estado/LOCALAPPDATA propios y socket tmux propio s121.
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-cap121", [int]$StepMs = 1500, [string[]]$Themes = @('dark', 'light', 'vscode'), [string]$Extra = '')
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s121scene'
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($t in $Themes) {
  Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
  wsl.exe -d Ubuntu -- bash -c 'tmux -L s121 kill-server 2>/dev/null; true' | Out-Null
  $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/s121iso/agm-helper'
  $env:AGM_TEST_STEP_MS = "$StepMs"
  $s = "theme:$t,treeopen:src/main.rs$Extra"
  $env:AGM_TEST_SCRIPT = $s
  $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 's121', '--session', 's121-0') -PassThru
  try {
    $n = ([regex]::Matches($s, ',').Count + 2)
    Start-Sleep -Milliseconds ($StepMs * $n + 5000)
    & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "121-$t.png")
  } finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s121 kill-server 2>/dev/null; true' | Out-Null
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
