<#
 cap114.ps1 - capturas de la story 114 (arbol con ignorados mostrados y filtro por nombre) con PrintWindow (solo la ventana propia).
 Necesita agcia.exe con --features test-hooks y, en WSL, /tmp/s114scene/proj (git + target/ + captura-*.png ignorados; ver la story)
 y /tmp/s114iso/agm-helper (helper del worktree, con tree_ignored). Estado/LOCALAPPDATA propios y socket tmux propio s114.
   .\cap114.ps1 -Exe C:\x\agcia.exe -Out C:\x\caps
#>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out, [string]$Root = "$env:TEMP\agm-cap114", [int]$StepMs = 1500, [string[]]$Themes = @('dark'))
if (Get-Process LogonUI -ErrorAction SilentlyContinue) { throw 'escritorio BLOQUEADO' }
$R = '/tmp/s114scene'
New-Item -ItemType Directory -Force $Out | Out-Null
$scenes = [ordered]@{
  'ignorados' = 'treeignored:show,expand:src,expand:target'
  'filtro'    = 'treefilter:tab,focustree'
  'filtro-ignorados' = 'treeignored:show,expand:target,treefilter:a'
  'ocultos'   = 'expand:src'
}
foreach ($t in $Themes) {
  foreach ($k in $scenes.Keys) {
    Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory "$Root\state", "$Root\local" -Force | Out-Null
    wsl.exe -d Ubuntu -- bash -c 'tmux -L s114 kill-server 2>/dev/null; true' | Out-Null
    $env:LOCALAPPDATA = "$Root\local"; $env:AGM_STATE_DIR = "$Root\state"; $env:AGM_HELPER_BIN = '/tmp/s114iso/agm-helper'
    $env:AGM_TEST_STEP_MS = "$StepMs"
    $s = "theme:$t," + $scenes[$k]
    $env:AGM_TEST_SCRIPT = $s
    $p = Start-Process -FilePath $Exe -ArgumentList @('--cmd', 'bash', '--cwd', "$R/proj", '--socket', 's114', '--session', 's114-0') -PassThru
    try {
      $n = ([regex]::Matches($s, ',').Count + 2)
      Start-Sleep -Milliseconds ($StepMs * $n + 5000)
      & "$PSScriptRoot\shot.ps1" -ProcessId $p.Id -Out (Join-Path $Out "114-$k-$t.png")
    } finally {
      Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
      wsl.exe -d Ubuntu -- bash -c 'tmux -L s114 kill-server 2>/dev/null; true' | Out-Null
    }
  }
}
Remove-Item $Root -Recurse -Force -ErrorAction SilentlyContinue
